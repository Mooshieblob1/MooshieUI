export type PromptDiffKind = "same" | "add" | "remove";

export interface PromptDiffToken {
  kind: PromptDiffKind;
  text: string;
}

export interface PromptDiffResult {
  mode: "tags" | "words";
  tokens: PromptDiffToken[];
  addedCount: number;
  removedCount: number;
  changed: boolean;
}

const MAX_LCS_CELLS = 160_000;

export function detectPromptDiffMode(prev: string, next: string): "tags" | "words" {
  return prev.includes(",") || next.includes(",") ? "tags" : "words";
}

export function tokenizePromptForDiff(prompt: string, mode: "tags" | "words"): string[] {
  const trimmed = prompt.trim();
  if (!trimmed) return [];
  if (mode === "tags") {
    return trimmed
      .split(",")
      .map((part) => part.trim())
      .filter((part) => part.length > 0);
  }
  return trimmed.split(/\s+/).filter((word) => word.length > 0);
}

function lcsDiffSlice(a: readonly string[], b: readonly string[]): PromptDiffToken[] {
  const m = a.length;
  const n = b.length;
  if (m === 0 && n === 0) return [];
  if (m === 0) return b.map((text) => ({ kind: "add", text }));
  if (n === 0) return a.map((text) => ({ kind: "remove", text }));

  if (m * n > MAX_LCS_CELLS) {
    // Bounded linear fallback when both prompts have hundreds of differing tokens.
    const bSet = new Set(b);
    const aSet = new Set(a);
    const out: PromptDiffToken[] = [];
    for (const token of a) {
      if (!bSet.has(token)) out.push({ kind: "remove", text: token });
    }
    for (const token of b) {
      out.push({ kind: aSet.has(token) ? "same" : "add", text: token });
    }
    return out;
  }

  const dp = new Int32Array((m + 1) * (n + 1));
  const width = n + 1;
  for (let i = m - 1; i >= 0; i--) {
    const rowOffset = i * width;
    const nextRowOffset = (i + 1) * width;
    for (let j = n - 1; j >= 0; j--) {
      if (a[i] === b[j]) {
        dp[rowOffset + j] = 1 + dp[nextRowOffset + j + 1];
      } else {
        const skipA = dp[nextRowOffset + j];
        const skipB = dp[rowOffset + j + 1];
        dp[rowOffset + j] = skipA >= skipB ? skipA : skipB;
      }
    }
  }

  const out: PromptDiffToken[] = [];
  let i = 0;
  let j = 0;
  while (i < m && j < n) {
    if (a[i] === b[j]) {
      out.push({ kind: "same", text: a[i] });
      i++;
      j++;
    } else if (dp[(i + 1) * width + j] >= dp[i * width + j + 1]) {
      out.push({ kind: "remove", text: a[i] });
      i++;
    } else {
      out.push({ kind: "add", text: b[j] });
      j++;
    }
  }
  while (i < m) {
    out.push({ kind: "remove", text: a[i++] });
  }
  while (j < n) {
    out.push({ kind: "add", text: b[j++] });
  }
  return out;
}

export function computePromptDiff(prev: string, next: string): PromptDiffResult {
  const mode = detectPromptDiffMode(prev, next);
  const a = tokenizePromptForDiff(prev, mode);
  const b = tokenizePromptForDiff(next, mode);

  let prefix = 0;
  while (prefix < a.length && prefix < b.length && a[prefix] === b[prefix]) {
    prefix++;
  }

  let suffix = 0;
  while (
    suffix < a.length - prefix &&
    suffix < b.length - prefix &&
    a[a.length - 1 - suffix] === b[b.length - 1 - suffix]
  ) {
    suffix++;
  }

  const tokens: PromptDiffToken[] = [];
  for (let k = 0; k < prefix; k++) {
    tokens.push({ kind: "same", text: a[k] });
  }

  const mid = lcsDiffSlice(
    a.slice(prefix, a.length - suffix),
    b.slice(prefix, b.length - suffix),
  );
  for (const tok of mid) {
    tokens.push(tok);
  }

  for (let k = a.length - suffix; k < a.length; k++) {
    tokens.push({ kind: "same", text: a[k] });
  }

  let addedCount = 0;
  let removedCount = 0;
  for (const tok of tokens) {
    if (tok.kind === "add") addedCount++;
    else if (tok.kind === "remove") removedCount++;
  }

  return {
    mode,
    tokens,
    addedCount,
    removedCount,
    changed: addedCount > 0 || removedCount > 0,
  };
}
