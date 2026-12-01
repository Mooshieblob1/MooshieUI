import type { LlmPresetManifest, OpenRouterPresetId } from "../types/index.js";

export const OPENROUTER_CREDITS_URL = "https://openrouter.ai/settings/credits";
export const COMFY_CREDITS_URL = "https://platform.comfy.org/profile";
export const COMFY_API_KEYS_URL = "https://platform.comfy.org/profile/api-keys";

export type OpenRouterRecoveryKind =
  | "insufficient_credits"
  | "rate_limited"
  | "comfy_insufficient_credits"
  | "comfy_rate_limited"
  | "comfy_invalid_key";

/**
 * Inspect an error message from the backend and decide if OpenRouter or Comfy
 * quick recovery actions (add credits / API keys / switch preset / switch to
 * local) apply.
 */
export function classifyOpenRouterError(
  msg: string,
  activeProvider?: string | null,
): OpenRouterRecoveryKind | null {
  const lower = (msg ?? "").toLowerCase();
  if (!lower) return null;
  if (lower.includes("comfy_insufficient_credits") || lower.includes("comfy_account_issue")) {
    return "comfy_insufficient_credits";
  }
  if (lower.includes("comfy_invalid_key")) {
    return "comfy_invalid_key";
  }
  if (lower.includes("comfy_rate_limited")) {
    return "comfy_rate_limited";
  }
  if (lower.includes("openrouter_insufficient_credits")) {
    return "insufficient_credits";
  }
  if (
    lower.includes("openrouter_free_rate_limited") ||
    lower.includes("openrouter_rate_limited")
  ) {
    return "rate_limited";
  }
  const providerLower = (activeProvider ?? "").trim().toLowerCase();
  const isComfy = providerLower === "comfy" || lower.includes("api.comfy.org");
  if (isComfy) {
    if (
      /\b402\b/.test(lower) ||
      lower.includes("insufficient credits") ||
      lower.includes("payment required")
    ) {
      return "comfy_insufficient_credits";
    }
    if (/\b(401|403)\b/.test(lower)) {
      return "comfy_invalid_key";
    }
    if (/\b429\b/.test(lower) || lower.includes("rate limit")) {
      return "comfy_rate_limited";
    }
    return null;
  }
  const isOpenRouter = providerLower === "openrouter" || lower.includes("openrouter");
  if (!isOpenRouter) return null;
  if (
    /\b402\b/.test(lower) ||
    lower.includes("insufficient credits") ||
    lower.includes("payment required")
  ) {
    return "insufficient_credits";
  }
  if (/\b429\b/.test(lower) || lower.includes("rate limit")) {
    return "rate_limited";
  }
  return null;
}

/**
 * Determine which curated OpenRouter preset is active, or `"custom"` when
 * overridden manually.
 */
export function resolveActiveOpenRouterPreset(
  provider:
    | { provider?: string; openrouter_preset?: string; model?: string }
    | null
    | undefined,
  manifest: LlmPresetManifest | null | undefined,
): OpenRouterPresetId | "custom" {
  if ((provider?.provider ?? "").trim().toLowerCase() !== "openrouter") {
    return "custom";
  }
  const explicit = (provider?.openrouter_preset ?? "").trim().toLowerCase();
  if (explicit === "free" || explicit === "balanced" || explicit === "quality") {
    return explicit;
  }
  if (explicit === "custom") {
    return "custom";
  }
  const model = (provider?.model ?? "").trim();
  if (manifest && model) {
    if (manifest.openrouter.free.primary_model === model) return "free";
    if (manifest.openrouter.balanced.primary_model === model) return "balanced";
    if (manifest.openrouter.quality.primary_model === model) return "quality";
  }
  return "custom";
}

/** Format a USD dollar amount cleanly (e.g. `$4.80`). */
export function formatUsd(amount: number): string {
  if (!Number.isFinite(amount)) return "$0.00";
  return `$${Math.max(0, amount).toFixed(2)}`;
}

/**
 * Restrict device-code links to HTTPS URLs on `x.ai` (or a subdomain) with no
 * userinfo or custom port.
 */
export function safeXaiUrl(value: string | undefined): string | null {
  if (!value) return null;
  try {
    const url = new URL(value);
    const host = url.hostname.toLowerCase();
    const onXai = host === "x.ai" || host.endsWith(".x.ai");
    return url.protocol === "https:" && onXai && !url.username && !url.password && !url.port
      ? url.href
      : null;
  } catch {
    return null;
  }
}
