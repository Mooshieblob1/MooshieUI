import { normalizeBridgeUrl } from "./bytes.ts";
import type { ExtensionSettings } from "./types.ts";
import { ext } from "./webext.ts";

const SETTINGS_KEY = "mooshieui_ext_settings_v1";

export const DEFAULT_SETTINGS: ExtensionSettings = {
  bridgeUrl: "http://127.0.0.1:3220",
  bridgeToken: "",
  badgesEnabled: true,
  badgeShowAllAi: true,
  disabledHosts: [],
  civitaiButtonsEnabled: true,
  booruBarEnabled: true,
  dragDockEnabled: true,
  trustmarkAutoScan: false,
};

export function sanitizeSettings(raw: unknown): ExtensionSettings {
  const obj = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const normalizedUrl =
    typeof obj.bridgeUrl === "string" ? normalizeBridgeUrl(obj.bridgeUrl) : null;
  const disabledHosts = Array.isArray(obj.disabledHosts)
    ? Array.from(
        new Set(
          obj.disabledHosts
            .filter((h): h is string => typeof h === "string")
            .map((h) => h.trim().toLowerCase())
            .filter(Boolean),
        ),
      )
    : [];

  return {
    bridgeUrl: normalizedUrl ?? DEFAULT_SETTINGS.bridgeUrl,
    bridgeToken: typeof obj.bridgeToken === "string" ? obj.bridgeToken.trim() : "",
    badgesEnabled:
      typeof obj.badgesEnabled === "boolean" ? obj.badgesEnabled : DEFAULT_SETTINGS.badgesEnabled,
    badgeShowAllAi:
      typeof obj.badgeShowAllAi === "boolean"
        ? obj.badgeShowAllAi
        : DEFAULT_SETTINGS.badgeShowAllAi,
    disabledHosts,
    civitaiButtonsEnabled:
      typeof obj.civitaiButtonsEnabled === "boolean"
        ? obj.civitaiButtonsEnabled
        : DEFAULT_SETTINGS.civitaiButtonsEnabled,
    booruBarEnabled:
      typeof obj.booruBarEnabled === "boolean"
        ? obj.booruBarEnabled
        : DEFAULT_SETTINGS.booruBarEnabled,
    dragDockEnabled:
      typeof obj.dragDockEnabled === "boolean"
        ? obj.dragDockEnabled
        : DEFAULT_SETTINGS.dragDockEnabled,
    trustmarkAutoScan:
      typeof obj.trustmarkAutoScan === "boolean"
        ? obj.trustmarkAutoScan
        : DEFAULT_SETTINGS.trustmarkAutoScan,
  };
}

export async function loadSettings(): Promise<ExtensionSettings> {
  const stored = await ext.storage.get(SETTINGS_KEY);
  return sanitizeSettings(stored[SETTINGS_KEY]);
}

export async function saveSettings(
  patch: Partial<ExtensionSettings>,
): Promise<ExtensionSettings> {
  const current = await loadSettings();
  const next = sanitizeSettings({ ...current, ...patch });
  await ext.storage.set({ [SETTINGS_KEY]: next });
  return next;
}

export function isHostDisabled(settings: ExtensionSettings, urlOrHost: string): boolean {
  let host = urlOrHost.trim().toLowerCase();
  if (host.includes("://")) {
    try {
      host = new URL(urlOrHost).hostname.toLowerCase();
    } catch {
      return false;
    }
  }
  return settings.disabledHosts.includes(host);
}

/**
 * Parse either the Pairing JSON block from MooshieUI Settings -> Browser extension
 * (`{"url":"http://127.0.0.1:3220","token":"..."}`) or a raw token string.
 */
export function parsePairingInput(
  raw: string,
): { url?: string; token: string } | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("{")) {
    try {
      const obj = JSON.parse(trimmed) as Record<string, unknown>;
      const token = typeof obj.token === "string" ? obj.token.trim() : "";
      if (!token) return null;
      const rawUrl = typeof obj.url === "string" ? normalizeBridgeUrl(obj.url) : null;
      return rawUrl ? { url: rawUrl, token } : { token };
    } catch {
      return null;
    }
  }
  if (/^\s*$/.test(trimmed) || trimmed.length < 8) return null;
  return { token: trimmed };
}
