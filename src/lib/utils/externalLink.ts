const EXTERNAL_PROTOCOLS = new Set(["http:", "https:", "mailto:"]);

export interface ExternalLinkClickEvent {
  type: string;
  button: number;
  defaultPrevented: boolean;
  target: {
    closest?: (selector: string) => {
      href: string;
      target: string;
      hasAttribute(name: string): boolean;
    } | null;
  } | null;
  preventDefault(): void;
  stopPropagation(): void;
  stopImmediatePropagation?: () => void;
}

/**
 * The URL a click on `anchor` should hand to the OS browser, or null when the
 * webview should handle it. Opens links that ask for a new tab, and any web
 * link that would otherwise navigate the app's own window away.
 */
export function externalLinkTarget(
  anchor: { href: string; target: string; hasAttribute(name: string): boolean },
  appOrigin: string,
): string | null {
  if (!anchor.href || anchor.hasAttribute("download")) return null;
  let url: URL;
  try {
    url = new URL(anchor.href);
  } catch {
    return null;
  }
  if (!EXTERNAL_PROTOCOLS.has(url.protocol)) return null;
  if (url.protocol === "mailto:") return url.href;
  if (anchor.target === "_blank" || url.origin !== appOrigin) return url.href;
  return null;
}

/**
 * Route an external link click to `onOpen`, preventing default navigation and
 * stopping propagation so downstream listeners (such as tauri-plugin-shell's
 * bubble handler on `document.body`) do not open a second identical tab.
 */
export function handleExternalLinkClick(
  event: ExternalLinkClickEvent,
  appOrigin: string,
  onOpen: (url: string) => void,
): boolean {
  if (event.defaultPrevented) return false;
  if (event.type === "click" && event.button !== 0) return false;
  if (event.type === "auxclick" && event.button !== 1) return false;
  const anchor = event.target?.closest?.("a[href]") ?? null;
  if (!anchor) return false;
  const url = externalLinkTarget(anchor, appOrigin);
  if (!url) return false;
  event.preventDefault();
  event.stopPropagation();
  event.stopImmediatePropagation?.();
  onOpen(url);
  return true;
}
