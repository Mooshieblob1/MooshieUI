import { bytesToBase64 } from "../shared/bytes.ts";
import { isHostDisabled } from "../shared/storage.ts";
import type { BgMessage, ExtensionImageTarget, ExtensionSettings } from "../shared/types.ts";
import { ext } from "../shared/webext.ts";
import { createShadowHost, el } from "./dom.ts";
import { findVisibleImageAtPoint, isValidImageUrl } from "./imageHitTest.ts";
import { showToast } from "./toast.ts";

const DOCK_CSS = `
  :host { all: initial; }
  .dock {
    position: fixed;
    right: 12px;
    top: 50%;
    transform: translateY(-50%);
    z-index: 2147483644;
    width: 142px;
    background: rgba(15, 16, 22, 0.94);
    border: 1px solid rgba(99, 102, 241, 0.55);
    border-radius: 14px;
    padding: 8px;
    box-shadow: 0 18px 36px rgba(0, 0, 0, 0.58);
    backdrop-filter: blur(8px);
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    color: #f4f4f5;
  }
  .dock-title {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: #a5b4fc;
    text-align: center;
    padding-bottom: 2px;
  }
  .zone {
    border: 1px dashed rgba(129, 140, 248, 0.45);
    border-radius: 9px;
    padding: 9px 8px;
    font-size: 11px;
    font-weight: 600;
    text-align: center;
    color: #e4e4e7;
    background: rgba(24, 25, 34, 0.9);
    transition: background 0.12s ease, border-color 0.12s ease, transform 0.12s ease;
  }
  .zone.active {
    background: rgba(79, 70, 229, 0.88);
    border-color: #c7d2fe;
    color: #ffffff;
    transform: scale(1.03);
  }
`;

interface DockZone {
  target: ExtensionImageTarget;
  label: string;
}

const DOCK_ZONES: ReadonlyArray<DockZone> = [
  { target: "metadata", label: "Load Recipe" },
  { target: "edit", label: "Image Edit" },
  { target: "reference", label: "Reference" },
  { target: "tagger", label: "Tag Image" },
];

function extractDraggedImageFromTarget(target: EventTarget | null): string | null {
  if (!(target instanceof Element)) return null;
  let img: HTMLImageElement | null = null;
  if (target instanceof HTMLImageElement) {
    img = target;
  } else {
    const directImgs = target.querySelectorAll("img");
    if (directImgs.length === 1) {
      img = directImgs[0];
    } else {
      const anchorImgs = target.closest("a")?.querySelectorAll("img");
      if (anchorImgs && anchorImgs.length === 1) {
        img = anchorImgs[0];
      }
    }
  }
  if (!img) return null;
  const url = img.currentSrc || img.src;
  return isValidImageUrl(url) ? url : null;
}

function extractImageUrlFromTransfer(dt: DataTransfer | null): string | null {
  if (!dt) return null;
  const uriList = dt.getData("text/uri-list");
  if (uriList) {
    const first = uriList
      .split(/\r?\n/)
      .map((s) => s.trim())
      .find((s) => s && !s.startsWith("#"));
    if (
      first &&
      (first.startsWith("http://") ||
        first.startsWith("https://") ||
        first.startsWith("data:image/"))
    ) {
      return first;
    }
  }
  const plain = dt.getData("text/plain")?.trim();
  if (
    plain &&
    (plain.startsWith("http://") || plain.startsWith("https://") || plain.startsWith("data:image/"))
  ) {
    if (/\.(png|jpe?g|webp|gif|jxl|avif)(\?|#|$)/i.test(plain) || plain.startsWith("data:image/")) {
      return plain;
    }
  }
  return null;
}

function transferHasPotentialImage(dt: DataTransfer | null): boolean {
  if (!dt) return false;
  const types = Array.from(dt.types ?? []);
  if (types.includes("Files")) {
    const items = Array.from(dt.items ?? []);
    return items.length === 0 || items.some((i) => i.type.startsWith("image/"));
  }
  return false;
}

export class DragDockController {
  private settings: ExtensionSettings;
  private host: HTMLDivElement | null = null;
  private draggedUrl: string | null = null;
  private hideTimer: ReturnType<typeof setTimeout> | null = null;
  private started = false;

  private readonly onDragStart = (e: DragEvent) => {
    if (!this.enabledForPage()) return;
    const hitUrl = findVisibleImageAtPoint(e.clientX, e.clientY);
    const url = hitUrl ?? extractDraggedImageFromTarget(e.target);
    if (!url) {
      this.draggedUrl = null;
      return;
    }
    this.draggedUrl = url;
    this.showDock();
  };

  private readonly onDragEnter = (e: DragEvent) => {
    if (!this.enabledForPage()) return;
    if (this.draggedUrl || transferHasPotentialImage(e.dataTransfer)) {
      this.clearHideTimer();
      this.showDock();
    }
  };

  private readonly onDragLeave = (e: DragEvent) => {
    if (!this.host) return;
    if (e.relatedTarget === null) {
      this.scheduleHide();
    }
  };

  private readonly onDragEnd = () => {
    this.draggedUrl = null;
    this.hideDock();
  };

  private readonly onDocDrop = (e: DragEvent) => {
    // Drops inside Shadow DOM zones stop propagation; drops outside close the dock.
    if (!this.host || e.composedPath().includes(this.host)) return;
    this.draggedUrl = null;
    this.hideDock();
  };

  constructor(settings: ExtensionSettings) {
    this.settings = settings;
  }

  private enabledForPage(): boolean {
    if (!this.settings.dragDockEnabled) return false;
    return !isHostDisabled(this.settings, location.href);
  }

  start(): void {
    if (this.started) return;
    this.started = true;
    document.addEventListener("dragstart", this.onDragStart, true);
    document.addEventListener("dragenter", this.onDragEnter, true);
    document.addEventListener("dragleave", this.onDragLeave, true);
    document.addEventListener("dragend", this.onDragEnd, true);
    document.addEventListener("drop", this.onDocDrop, true);
  }

  updateSettings(next: ExtensionSettings): void {
    this.settings = next;
    if (!this.enabledForPage()) {
      this.draggedUrl = null;
      this.hideDock();
    }
  }

  stop(): void {
    if (this.started) {
      document.removeEventListener("dragstart", this.onDragStart, true);
      document.removeEventListener("dragenter", this.onDragEnter, true);
      document.removeEventListener("dragleave", this.onDragLeave, true);
      document.removeEventListener("dragend", this.onDragEnd, true);
      document.removeEventListener("drop", this.onDocDrop, true);
      this.started = false;
    }
    this.draggedUrl = null;
    this.hideDock();
  }

  private clearHideTimer(): void {
    if (this.hideTimer) {
      clearTimeout(this.hideTimer);
      this.hideTimer = null;
    }
  }

  private scheduleHide(): void {
    this.clearHideTimer();
    this.hideTimer = setTimeout(() => {
      this.hideDock();
    }, 220);
  }

  private showDock(): void {
    this.clearHideTimer();
    if (this.host && this.host.isConnected) return;

    const { host, shadow } = createShadowHost("mooshieui-ext-dock-host", DOCK_CSS);
    const dock = el("div", { className: "dock" }, [
      el("div", { className: "dock-title", text: "Drop to MooshieUI" }),
    ]);

    for (const zoneSpec of DOCK_ZONES) {
      const zone = el("div", { className: "zone", text: zoneSpec.label });
      zone.addEventListener("dragenter", (e) => {
        e.preventDefault();
        this.clearHideTimer();
        zone.classList.add("active");
      });
      zone.addEventListener("dragover", (e) => {
        e.preventDefault();
        if (e.dataTransfer) {
          e.dataTransfer.dropEffect = "copy";
        }
        this.clearHideTimer();
        zone.classList.add("active");
      });
      zone.addEventListener("dragleave", () => {
        zone.classList.remove("active");
      });
      zone.addEventListener("drop", (e) => {
        e.preventDefault();
        e.stopPropagation();
        zone.classList.remove("active");
        const droppedUrl = this.draggedUrl ?? extractImageUrlFromTransfer(e.dataTransfer);
        const file = Array.from(e.dataTransfer?.files ?? []).find((f) =>
          f.type.startsWith("image/"),
        );
        this.draggedUrl = null;
        this.hideDock();
        void this.dispatchDrop(zoneSpec.target, droppedUrl, file);
      });
      dock.appendChild(zone);
    }

    shadow.appendChild(dock);
    this.host = host;
  }

  private hideDock(): void {
    this.clearHideTimer();
    this.host?.remove();
    this.host = null;
  }

  private async dispatchDrop(
    target: ExtensionImageTarget,
    url: string | null,
    file?: File,
  ): Promise<void> {
    if (url) {
      if (target === "tagger") {
        await ext.runtime.sendMessage({
          type: "INTERROGATE_URL",
          url,
        } satisfies BgMessage);
      } else {
        await ext.runtime.sendMessage({
          type: "SEND_IMAGE_URL",
          url,
          target,
          pageTitle: document.title,
          focus: false,
        } satisfies BgMessage);
      }
      return;
    }

    if (file) {
      const bytes = new Uint8Array(await file.arrayBuffer());
      const imageBase64 = bytesToBase64(bytes);
      if (target === "tagger") {
        await ext.runtime.sendMessage({
          type: "INTERROGATE_BASE64",
          imageBase64,
        } satisfies BgMessage);
      } else {
        const resp = (await ext.runtime.sendMessage({
          type: "SEND_IMAGE_BASE64",
          imageBase64,
          filename: file.name,
          mimeType: file.type,
          target,
          pageTitle: document.title,
          focus: false,
        } satisfies BgMessage)) as { ok?: boolean; error?: string };
        showToast(
          resp?.ok ? "success" : "error",
          resp?.ok ? `Sent ${file.name} to MooshieUI` : "Import failed",
          resp?.ok ? target : resp?.error,
        );
      }
      return;
    }

    showToast("info", "Drop an image or image URL onto a MooshieUI dock zone.");
  }
}
