import { isHostDisabled } from "../shared/storage.ts";
import type { BgMessage, ExtensionSettings, ImageInspectResult } from "../shared/types.ts";
import { ext } from "../shared/webext.ts";
import { createShadowHost, el, makeSparkIcon } from "./dom.ts";
import {
  isElementTrulyVisible,
  isExtensionElement,
  isImageOccluded,
} from "./imageHitTest.ts";
import { openInspectPopover } from "./popover.ts";

const BADGE_CSS = `
  :host { all: initial; }
  .layer {
    position: fixed;
    inset: 0;
    z-index: 2147483640;
    pointer-events: none;
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  }
  .badge {
    position: fixed;
    pointer-events: auto;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px 7px;
    border-radius: 999px;
    background: rgba(15, 16, 22, 0.88);
    color: #f4f4f5;
    border: 1px solid rgba(99, 102, 241, 0.72);
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.02em;
    line-height: 1.2;
    cursor: pointer;
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.42);
    backdrop-filter: blur(6px);
    transition: transform 0.12s ease, background 0.12s ease;
  }
  .badge:hover {
    transform: translateY(-1px);
    background: rgba(79, 70, 229, 0.94);
    color: #fff;
  }
  .badge.other {
    border-color: rgba(161, 161, 170, 0.65);
    color: #e4e4e7;
  }
  .badge.other:hover {
    background: rgba(63, 63, 70, 0.96);
  }
`;

const MIN_DIMENSION = 256;
const MAX_CONCURRENT = 3;

interface TrackedImage {
  img: HTMLImageElement;
  url: string;
  result: ImageInspectResult;
  badgeEl: HTMLButtonElement;
}

export class BadgeController {
  private settings: ExtensionSettings;
  private host: HTMLDivElement | null = null;
  private layer: HTMLDivElement | null = null;
  private io: IntersectionObserver | null = null;
  private mo: MutationObserver | null = null;
  private activeCount = 0;
  private queue: Array<{ img: HTMLImageElement; url: string }> = [];
  private queuedSet = new Set<HTMLImageElement>();
  private scannedUrls = new WeakMap<HTMLImageElement, string>();
  private tracked = new Map<HTMLImageElement, TrackedImage>();
  private rafScheduled = false;
  private rescanTimer: ReturnType<typeof setTimeout> | null = null;

  private readonly onReposition = () => this.schedulePositionUpdate();

  constructor(settings: ExtensionSettings) {
    this.settings = settings;
  }

  private enabledForPage(): boolean {
    if (!this.settings.badgesEnabled) return false;
    return !isHostDisabled(this.settings, location.href);
  }

  start(): void {
    this.stop();
    if (!this.enabledForPage()) return;

    const { host, shadow } = createShadowHost("mooshieui-ext-badges-host", BADGE_CSS);
    const layer = el("div", { className: "layer" });
    shadow.appendChild(layer);
    this.host = host;
    this.layer = layer;

    this.io = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting && entry.target instanceof HTMLImageElement) {
            this.considerImage(entry.target);
          }
        }
        this.schedulePositionUpdate();
      },
      { rootMargin: "200px" },
    );

    this.mo = new MutationObserver((mutations) => {
      let needsRescan = false;
      for (const m of mutations) {
        if (m.type === "attributes") {
          if (m.target instanceof Element && isExtensionElement(m.target)) continue;
          if (m.target instanceof HTMLImageElement) {
            const liveUrl = m.target.currentSrc || m.target.src;
            const entry = this.tracked.get(m.target);
            if (entry && liveUrl !== entry.url) {
              this.removeTracked(m.target);
              this.scannedUrls.delete(m.target);
            } else if (m.attributeName === "src" || m.attributeName === "srcset") {
              this.scannedUrls.delete(m.target);
            }
            this.considerImage(m.target);
          } else {
            needsRescan = true;
          }
          continue;
        }

        m.addedNodes.forEach((node) => {
          if (node instanceof HTMLImageElement) {
            this.observeImage(node);
          } else if (node instanceof Element && !isExtensionElement(node)) {
            node.querySelectorAll("img").forEach((img) => this.observeImage(img));
            needsRescan = true;
          }
        });
        m.removedNodes.forEach((node) => {
          if (node instanceof HTMLImageElement) {
            this.removeTracked(node);
          } else if (node instanceof Element && !isExtensionElement(node)) {
            node.querySelectorAll("img").forEach((img) => this.removeTracked(img));
            needsRescan = true;
          }
        });
      }
      this.schedulePositionUpdate();
      if (needsRescan) this.scheduleVisibleRescan();
    });

    document.querySelectorAll("img").forEach((img) => this.observeImage(img));
    this.mo.observe(document.documentElement || document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["src", "srcset", "style", "class", "aria-hidden"],
    });
    window.addEventListener("scroll", this.onReposition, { passive: true, capture: true });
    window.addEventListener("resize", this.onReposition, { passive: true });
  }

  updateSettings(next: ExtensionSettings): void {
    const prevShowAll = this.settings.badgeShowAllAi;
    const prevAutoTm = this.settings.trustmarkAutoScan;
    const prevEnabled = this.enabledForPage();
    this.settings = next;
    const nextEnabled = this.enabledForPage();

    if (!nextEnabled) {
      this.stop();
      return;
    }
    if (!prevEnabled || prevShowAll !== next.badgeShowAllAi || prevAutoTm !== next.trustmarkAutoScan) {
      this.scannedUrls = new WeakMap<HTMLImageElement, string>();
      this.start();
    }
  }

  stop(): void {
    this.io?.disconnect();
    this.io = null;
    this.mo?.disconnect();
    this.mo = null;
    if (this.rescanTimer) {
      clearTimeout(this.rescanTimer);
      this.rescanTimer = null;
    }
    this.queue = [];
    this.queuedSet.clear();
    this.tracked.forEach((entry) => entry.badgeEl.remove());
    this.tracked.clear();
    this.host?.remove();
    this.host = null;
    this.layer = null;
    window.removeEventListener("scroll", this.onReposition, true);
    window.removeEventListener("resize", this.onReposition);
  }

  private observeImage(img: HTMLImageElement): void {
    this.io?.observe(img);
    this.considerImage(img);
  }

  private removeTracked(img: HTMLImageElement): void {
    const entry = this.tracked.get(img);
    if (entry) {
      entry.badgeEl.remove();
      this.tracked.delete(img);
    }
    this.queuedSet.delete(img);
  }

  private scheduleVisibleRescan(): void {
    if (this.rescanTimer) clearTimeout(this.rescanTimer);
    this.rescanTimer = setTimeout(() => {
      this.rescanTimer = null;
      if (!this.enabledForPage()) return;
      document.querySelectorAll("img").forEach((img) => this.considerImage(img));
    }, 250);
  }

  private considerImage(img: HTMLImageElement): void {
    if (!this.enabledForPage() || !img.isConnected) return;
    if (!img.complete) {
      img.addEventListener("load", () => this.considerImage(img), { once: true });
      return;
    }
    if (!isElementTrulyVisible(img)) return;
    const rect = img.getBoundingClientRect();
    const longestRendered = Math.max(rect.width, rect.height);
    const longestNatural = Math.max(img.naturalWidth || 0, img.naturalHeight || 0);
    if (longestNatural < MIN_DIMENSION && longestRendered < MIN_DIMENSION) return;
    if (rect.width < 120 || rect.height < 120) return;
    if (isImageOccluded(img, rect)) return;

    const url = img.currentSrc || img.src;
    if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) return;
    if (this.scannedUrls.get(img) === url) return;
    if (this.queuedSet.has(img)) return;

    this.queuedSet.add(img);
    this.queue.push({ img, url });
    this.pumpQueue();
  }

  private pumpQueue(): void {
    while (this.activeCount < MAX_CONCURRENT && this.queue.length > 0) {
      const item = this.queue.shift()!;
      this.queuedSet.delete(item.img);
      if (!item.img.isConnected) continue;

      this.scannedUrls.set(item.img, item.url);
      this.activeCount++;
      void this.inspectOne(item.img, item.url).finally(() => {
        this.activeCount--;
        this.pumpQueue();
      });
    }
  }

  private async inspectOne(img: HTMLImageElement, url: string): Promise<void> {
    let resp: { ok?: boolean; result?: ImageInspectResult | null } | undefined;
    try {
      resp = (await ext.runtime.sendMessage({
        type: "INSPECT_IMAGE_URL",
        url,
      } satisfies BgMessage)) as { ok?: boolean; result?: ImageInspectResult | null };
    } catch {
      return;
    }

    const result = resp?.result;
    if (!result || !img.isConnected || !this.layer) return;
    if ((img.currentSrc || img.src) !== url) {
      this.scannedUrls.delete(img);
      return;
    }
    if (!isElementTrulyVisible(img) || isImageOccluded(img, img.getBoundingClientRect())) {
      this.scannedUrls.delete(img);
      return;
    }
    const shouldShow =
      result.isMooshieUi || (this.settings.badgeShowAllAi && result.isAi && !!result.badgeLabel);
    if (!shouldShow || !result.badgeLabel) return;

    this.removeTracked(img);
    const isTmVerified = result.trustmark?.status === "mooshieui";
    const badgeBtn = el(
      "button",
      {
        className: result.isMooshieUi ? "badge" : "badge other",
        type: "button",
        text: isTmVerified ? "MooshieUI (TrustMark)" : result.badgeLabel,
        title: "Inspect AI provenance and generation recipe",
      },
      [makeSparkIcon()],
    );
    badgeBtn.insertBefore(badgeBtn.lastChild!, badgeBtn.firstChild);
    badgeBtn.onclick = (e) => {
      e.preventDefault();
      e.stopPropagation();
      if ((img.currentSrc || img.src) !== url) {
        this.removeTracked(img);
        this.scannedUrls.delete(img);
        this.considerImage(img);
        return;
      }
      openInspectPopover(result);
    };

    this.layer.appendChild(badgeBtn);
    this.tracked.set(img, { img, url, result, badgeEl: badgeBtn });
    this.schedulePositionUpdate();
  }

  private schedulePositionUpdate(): void {
    if (this.rafScheduled || this.tracked.size === 0) return;
    this.rafScheduled = true;
    requestAnimationFrame(() => {
      this.rafScheduled = false;
      this.tracked.forEach((entry, img) => {
        if (!img.isConnected) {
          this.removeTracked(img);
          return;
        }
        const liveUrl = img.currentSrc || img.src;
        if (liveUrl !== entry.url) {
          this.removeTracked(img);
          this.scannedUrls.delete(img);
          this.considerImage(img);
          return;
        }
        const rect = img.getBoundingClientRect();
        const visible =
          rect.width >= 96 &&
          rect.height >= 96 &&
          rect.bottom > 0 &&
          rect.right > 0 &&
          rect.top < window.innerHeight &&
          rect.left < window.innerWidth &&
          isElementTrulyVisible(img) &&
          !isImageOccluded(img, rect);
        if (!visible) {
          entry.badgeEl.style.display = "none";
          return;
        }
        entry.badgeEl.style.display = "inline-flex";
        entry.badgeEl.style.top = `${Math.round(rect.top + 8)}px`;
        entry.badgeEl.style.left = `${Math.round(rect.left + 8)}px`;
      });
    });
  }
}
