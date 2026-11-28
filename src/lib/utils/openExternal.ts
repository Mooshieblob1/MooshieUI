import { isTauri } from "./ipc.js";
import { handleExternalLinkClick, type ExternalLinkClickEvent } from "./externalLink.js";

const HANDLER_KEY = Symbol.for("mooshieui.externalLinkHandler");
let installed = false;

/** Open a URL in the OS browser (Tauri) or a new tab (browser mode). */
export async function openExternalUrl(url: string): Promise<void> {
  if (isTauri) {
    const { open } = await import("@tauri-apps/plugin-shell");
    await open(url);
  } else {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

/**
 * The desktop webview ignores `<a target="_blank">` (nothing opens), so route
 * clicks on external links through the OS browser. Runs in the capture phase so
 * a link's own `stopPropagation()` (card links inside clickable cards) can't
 * hide the click, and stops propagation itself so `tauri-plugin-shell`'s
 * `document.body` bubble listener (`init-iife.js`, which ignores
 * `defaultPrevented`) does not open a second identical tab. Browser mode keeps
 * the browser's own link handling.
 */
export function installExternalLinkHandler(): void {
  if (!isTauri || installed) return;
  installed = true;

  const store = window as unknown as Record<symbol, ((event: MouseEvent) => void) | undefined>;
  const prev = store[HANDLER_KEY];
  if (prev) {
    document.removeEventListener("click", prev, true);
    document.removeEventListener("auxclick", prev, true);
  }

  const handle = (event: MouseEvent) => {
    handleExternalLinkClick(
      event as unknown as ExternalLinkClickEvent,
      window.location.origin,
      (url) => {
        openExternalUrl(url).catch((err) => console.error("[openExternal] failed to open", url, err));
      },
    );
  };

  store[HANDLER_KEY] = handle;
  document.addEventListener("click", handle, true);
  document.addEventListener("auxclick", handle, true);
}
