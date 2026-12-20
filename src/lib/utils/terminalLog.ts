export type LogLevel = "error" | "warn" | "info" | "plain";

export interface ClearAnchor {
  tailLines: string[];
  count: number;
}

export interface LogEntry {
  id: number;
  text: string;
  level: LogLevel;
}

const ANSI_CSI_RE = /\x1b\[[0-9;?]*[ -/]*[@-~]/g;
const ANSI_OSC_RE = /\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g;

/**
 * Strip ANSI color/cursor escapes and collapse bare `\r` progress overwrites
 * (e.g. tqdm bars) to their final non-empty segment.
 */
export function stripAnsiAndCr(raw: string): string {
  const noAnsi = raw.replace(ANSI_CSI_RE, "").replace(ANSI_OSC_RE, "");
  if (!noAnsi.includes("\r")) return noAnsi;
  const parts = noAnsi.split("\r");
  for (let i = parts.length - 1; i >= 0; i--) {
    if (parts[i].length > 0) return parts[i];
  }
  return "";
}

/** Classify a log line by severity for coloring and error-only filtering. */
export function classifyLogLine(line: string): LogLevel {
  const lower = line.toLowerCase();
  if (
    lower.includes("[error]") ||
    lower.includes(" error ") ||
    /\berror:/i.test(line) ||
    /^\s*(?:\[\d{4}-[^\]]+\]\s+)?error\b/i.test(line) ||
    /\b(?:runtime|value|type|key|os|attribute|import|module|index|memory|outofmemory)error\b/i.test(line) ||
    lower.includes("traceback (most recent call last)") ||
    lower.includes("cuda error") ||
    lower.includes("hip error") ||
    lower.includes("out of memory") ||
    lower.includes("comfyui execution_error") ||
    lower.includes("[exception]") ||
    lower.includes("exception:") ||
    lower.includes("failed to ") ||
    /\bffmpeg\b.*\b(?:error|failed|exited with)\b/i.test(line)
  ) {
    return "error";
  }
  if (
    lower.includes("[warn]") ||
    lower.includes(" warn ") ||
    /\b(?:user|deprecation|future|runtime)?warning[:\]]?/i.test(line)
  ) {
    return "warn";
  }
  if (
    lower.includes("[info]") ||
    lower.includes(" info ") ||
    lower.includes("prompt executed in")
  ) {
    return "info";
  }
  return "plain";
}

/** Snapshot the end of the current log buffer so Clear survives polling. */
export function computeClearAnchor(lines: readonly string[]): ClearAnchor | null {
  if (lines.length === 0) return null;
  const keep = Math.min(3, lines.length);
  return {
    tailLines: lines.slice(lines.length - keep),
    count: lines.length,
  };
}

/** Slice only lines added after `anchor`. Resets to 0 if the log was truncated/rotated away. */
export function sliceAfterClear(
  lines: readonly string[],
  anchor: ClearAnchor | null,
): { lines: string[]; offset: number } {
  if (!anchor || lines.length === 0 || anchor.tailLines.length === 0) {
    return { lines: [...lines], offset: 0 };
  }
  const k = anchor.tailLines.length;
  if (lines.length < k) {
    return { lines: [...lines], offset: 0 };
  }

  const maxStart = Math.min(lines.length, anchor.count) - k;
  for (let start = maxStart; start >= 0; start--) {
    let matched = true;
    for (let j = 0; j < k; j++) {
      if (lines[start + j] !== anchor.tailLines[j]) {
        matched = false;
        break;
      }
    }
    if (matched) {
      const sliceStart = start + k;
      return { lines: lines.slice(sliceStart), offset: sliceStart };
    }
  }

  // Rolling window rotated some of the anchor's leading lines off index 0.
  for (let m = k - 1; m >= 1; m--) {
    const suffix = anchor.tailLines.slice(k - m);
    if (suffix.every((l) => l.trim().length === 0)) continue;
    let matched = true;
    for (let j = 0; j < m; j++) {
      if (lines[j] !== suffix[j]) {
        matched = false;
        break;
      }
    }
    if (matched) {
      return { lines: lines.slice(m), offset: m };
    }
  }

  return { lines: [...lines], offset: 0 };
}

function isTracebackContinuation(line: string, level: LogLevel): boolean {
  if (level === "error") return true;
  if (/^\s+/.test(line)) return true;
  if (/^File\s+"/.test(line.trim())) return true;
  return false;
}

/**
 * Clean, classify, and filter log lines. When `errorsOnly` is enabled, full
 * Python traceback blocks following `Traceback (most recent call last):`
 * stay visible alongside standalone error lines.
 */
export function filterLogEntries(
  lines: readonly string[],
  offset: number,
  errorsOnly: boolean,
  query: string,
): LogEntry[] {
  const needle = query.trim().toLowerCase();
  const out: LogEntry[] = [];
  let inTraceback = false;

  for (let i = 0; i < lines.length; i++) {
    const text = stripAnsiAndCr(lines[i]);
    const level = classifyLogLine(text);

    if (text.toLowerCase().includes("traceback (most recent call last)")) {
      inTraceback = true;
    } else if (inTraceback && !isTracebackContinuation(text, level)) {
      inTraceback = false;
    }

    if (errorsOnly && level !== "error" && !inTraceback) {
      continue;
    }
    if (needle && !text.toLowerCase().includes(needle)) {
      continue;
    }

    out.push({ id: offset + i, text, level });
  }

  return out;
}

/** Build a concise technical summary from a `comfyui:execution_error` payload. */
export function formatExecutionErrorSummary(
  data: unknown,
  fallbackMessage = "",
): { detail: string; nodeType?: string } {
  if (data == null) {
    return { detail: fallbackMessage };
  }
  if (typeof data === "string") {
    const trimmed = stripAnsiAndCr(data).trim();
    return { detail: trimmed || fallbackMessage };
  }
  if (typeof data !== "object") {
    return { detail: String(data) || fallbackMessage };
  }

  const obj = data as Record<string, unknown>;
  const nodeType = typeof obj.node_type === "string" && obj.node_type.trim()
    ? obj.node_type.trim()
    : undefined;
  const excType = typeof obj.exception_type === "string" ? obj.exception_type.trim() : "";
  const excMsg = typeof obj.exception_message === "string"
    ? stripAnsiAndCr(obj.exception_message).trim()
    : typeof obj.error === "string"
      ? stripAnsiAndCr(obj.error).trim()
      : "";

  const headerParts: string[] = [];
  if (nodeType) headerParts.push(`[${nodeType}]`);
  if (excType && excMsg) {
    headerParts.push(excMsg.startsWith(excType) ? excMsg : `${excType}: ${excMsg}`);
  } else if (excMsg) {
    headerParts.push(excMsg);
  } else if (excType) {
    headerParts.push(excType);
  }

  const tbRaw = obj.traceback;
  const tbLines: string[] = Array.isArray(tbRaw)
    ? tbRaw.flatMap((entry) => String(entry).split("\n"))
    : typeof tbRaw === "string"
      ? tbRaw.split("\n")
      : [];
  const cleanTb = tbLines
    .map((l) => stripAnsiAndCr(l).trimEnd())
    .filter((l) => l.trim().length > 0);
  const tbTail = cleanTb.slice(-3);

  const lines: string[] = [];
  if (headerParts.length > 0) {
    lines.push(headerParts.join(" "));
  }
  if (tbTail.length > 0) {
    const headerJoined = lines.join(" ");
    const extra = tbTail.filter((l) => !headerJoined.includes(l.trim()));
    if (extra.length > 0) {
      lines.push(...extra);
    }
  }

  let detail = lines.join("\n").trim();
  if (!detail) detail = fallbackMessage;
  if (detail.length > 600) {
    detail = `${detail.slice(0, 597)}...`;
  }
  return { detail, nodeType };
}
