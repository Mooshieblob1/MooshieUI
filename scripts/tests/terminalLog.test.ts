import assert from "node:assert/strict";
import test from "node:test";
import {
  classifyLogLine,
  computeClearAnchor,
  filterLogEntries,
  formatExecutionErrorSummary,
  sliceAfterClear,
  stripAnsiAndCr,
} from "../../src/lib/utils/terminalLog.ts";

test("stripAnsiAndCr removes CSI/OSC sequences and collapses carriage returns", () => {
  assert.equal(stripAnsiAndCr("\x1b[31mError:\x1b[0m bad frame"), "Error: bad frame");
  assert.equal(
    stripAnsiAndCr("\x1b]0;ComfyUI\x07\x1b[32m10%\r50%\r100%\x1b[0m\r"),
    "100%",
  );
  assert.equal(stripAnsiAndCr("plain line"), "plain line");
});

test("classifyLogLine detects errors, warnings, info, and plain lines", () => {
  assert.equal(classifyLogLine("RuntimeError: ffmpeg exited with status 1"), "error");
  assert.equal(classifyLogLine("Traceback (most recent call last):"), "error");
  assert.equal(classifyLogLine("[2026-12-20T12:00:00] ERROR mooshie - crash"), "error");
  assert.equal(classifyLogLine("[2026-12-20T12:00:00] WARN  mooshie - slow disk"), "warn");
  assert.equal(classifyLogLine("UserWarning: deprecated option"), "warn");
  assert.equal(classifyLogLine("Prompt executed in 12.34 seconds"), "info");
  assert.equal(classifyLogLine("  0%|          | 0/20"), "plain");
});

test("ClearAnchor hides existing lines across polls and shows only new or rotated output", () => {
  const initial = ["line 1", "line 2", "line 3", "line 4"];
  const anchor = computeClearAnchor(initial);
  assert.ok(anchor);

  assert.deepEqual(sliceAfterClear(initial, anchor), { lines: [], offset: 4 });

  const appended = [...initial, "line 5", "line 6"];
  assert.deepEqual(sliceAfterClear(appended, anchor), {
    lines: ["line 5", "line 6"],
    offset: 4,
  });

  // Rolling window of fixed size 4 drops "line 1" and "line 2" after 2 new lines arrive.
  const rolled = ["line 3", "line 4", "line 5", "line 6"];
  assert.deepEqual(sliceAfterClear(rolled, anchor), {
    lines: ["line 5", "line 6"],
    offset: 2,
  });

  // Truncated/restarted log resets back to offset 0.
  const restarted = ["starting ComfyUI..."];
  assert.deepEqual(sliceAfterClear(restarted, anchor), {
    lines: ["starting ComfyUI..."],
    offset: 0,
  });
});

test("filterLogEntries keeps Python traceback bodies in errorsOnly mode and filters by query", () => {
  const lines = [
    "[INFO] Loading model",
    "Traceback (most recent call last):",
    '  File "video.py", line 42, in encode',
    "    run_ffmpeg(frames)",
    "RuntimeError: ffmpeg broken pipe",
    "Prompt executed in 1.00 seconds",
  ];

  const onlyErrors = filterLogEntries(lines, 10, true, "");
  assert.deepEqual(
    onlyErrors.map((e) => [e.id, e.text]),
    [
      [11, "Traceback (most recent call last):"],
      [12, '  File "video.py", line 42, in encode'],
      [13, "    run_ffmpeg(frames)"],
      [14, "RuntimeError: ffmpeg broken pipe"],
    ],
  );

  const filtered = filterLogEntries(lines, 0, false, "ffmpeg");
  assert.deepEqual(
    filtered.map((e) => e.text),
    ["    run_ffmpeg(frames)", "RuntimeError: ffmpeg broken pipe"],
  );
});

test("formatExecutionErrorSummary extracts node type, exception, and traceback tail", () => {
  const summary = formatExecutionErrorSummary({
    node_type: "MooshieSaveVideo",
    exception_type: "RuntimeError",
    exception_message: "Encoder failed",
    traceback: [
      '  File "a.py", line 1',
      '  File "b.py", line 9',
      "    encode()",
      "RuntimeError: Encoder failed",
    ],
  });
  assert.equal(summary.nodeType, "MooshieSaveVideo");
  assert.match(summary.detail, /^\[MooshieSaveVideo\] RuntimeError: Encoder failed/);
  assert.match(summary.detail, /File "b\.py"/);
});
