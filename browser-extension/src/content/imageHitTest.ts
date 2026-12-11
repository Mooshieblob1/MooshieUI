export interface HitStackCandidate {
  tag: string;
  visible: boolean;
  isExtensionHost: boolean;
  opaqueBg: boolean;
  isRoot: boolean;
  imageUrl: string | null;
  bgImageUrl: string | null;
}

export function isValidImageUrl(url: string | null | undefined): url is string {
  return (
    typeof url === "string" &&
    (url.startsWith("http://") || url.startsWith("https://") || url.startsWith("data:image/"))
  );
}

export function parseCssAlpha(color: string): number {
  const trimmed = color.trim().toLowerCase();
  if (!trimmed || trimmed === "transparent" || trimmed === "none") return 0;

  // CSS Color 4 slash syntax: rgb(0 0 0 / 0.9) or rgb(0 0 0 / 90%)
  const slashMatch = trimmed.match(/\/\s*([0-9.]+%?)\s*\)$/);
  if (slashMatch) {
    const raw = slashMatch[1];
    const parsed = raw.endsWith("%") ? parseFloat(raw) / 100 : parseFloat(raw);
    if (!Number.isFinite(parsed)) return 0;
    return Math.min(1, Math.max(0, parsed));
  }

  // Legacy comma syntax: rgba(r, g, b, a)
  const rgbaMatch = trimmed.match(/^rgba\([^,]+,[^,]+,[^,]+,\s*([0-9.]+)\s*\)$/);
  if (rgbaMatch) {
    const parsed = parseFloat(rgbaMatch[1]);
    if (!Number.isFinite(parsed)) return 0;
    return Math.min(1, Math.max(0, parsed));
  }

  // Solid colors (rgb(...), hex, named) default to opaque 1
  return 1;
}

export function isOpaqueBackground(color: string): boolean {
  return parseCssAlpha(color) >= 0.85;
}

export function extractCssBackgroundUrl(backgroundImage: string): string | null {
  if (!backgroundImage || backgroundImage === "none") return null;
  const regex = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]+))\s*\)/gi;
  let match: RegExpExecArray | null;
  while ((match = regex.exec(backgroundImage)) !== null) {
    const raw = (match[1] ?? match[2] ?? match[3] ?? "").trim();
    if (isValidImageUrl(raw)) {
      return raw;
    }
  }
  return null;
}

/**
 * Walk a top-to-bottom hit-test stack and return the topmost actually-visible
 * image or CSS background-image URL without piercing through opaque lightboxes.
 */
export function pickVisibleImageFromStack(candidates: HitStackCandidate[]): string | null {
  let firstBgUrl: string | null = null;
  for (const item of candidates) {
    if (item.isExtensionHost || !item.visible) continue;
    if (item.tag === "img" && isValidImageUrl(item.imageUrl)) {
      return item.imageUrl;
    }
    if (!firstBgUrl && isValidImageUrl(item.bgImageUrl)) {
      firstBgUrl = item.bgImageUrl;
    }
    if (item.opaqueBg && !item.isRoot) {
      return firstBgUrl;
    }
  }
  return firstBgUrl;
}

export function isExtensionElement(el: Element): boolean {
  return typeof el.id === "string" && el.id.startsWith("mooshieui-ext-");
}

export function isElementTrulyVisible(el: Element): boolean {
  let cur: Element | null = el;
  while (cur) {
    if (
      cur.hasAttribute("inert") ||
      cur.hasAttribute("hidden") ||
      cur.getAttribute("aria-hidden") === "true"
    ) {
      return false;
    }
    const cs = getComputedStyle(cur);
    if (cs.display === "none") return false;
    if (cs.visibility === "hidden" || cs.visibility === "collapse") return false;
    const opacity = parseFloat(cs.opacity || "1");
    if (Number.isFinite(opacity) && opacity <= 0.05) return false;
    cur = cur.parentElement;
  }
  return true;
}

export function isImageOccluded(img: HTMLImageElement, rect: DOMRect): boolean {
  const left = Math.max(0, rect.left);
  const right = Math.min(window.innerWidth, rect.right);
  const top = Math.max(0, rect.top);
  const bottom = Math.min(window.innerHeight, rect.bottom);
  if (right - left < 8 || bottom - top < 8) return true;

  const cx = (left + right) / 2;
  const cy = (top + bottom) / 2;
  const stack = document.elementsFromPoint(cx, cy);
  for (const el of stack) {
    if (el === img) return false;
    if (isExtensionElement(el)) continue;
    if (!isElementTrulyVisible(el)) continue;

    const tag = el.tagName.toLowerCase();
    if (tag === "img" || tag === "canvas" || tag === "video") {
      return true;
    }
    if (!el.contains(img) && el !== document.body && el !== document.documentElement) {
      const cs = getComputedStyle(el);
      if (isOpaqueBackground(cs.backgroundColor)) {
        return true;
      }
    }
  }
  return true;
}

export function findVisibleImageAtPoint(x: number, y: number): string | null {
  const stack = document.elementsFromPoint(x, y);
  const candidates: HitStackCandidate[] = stack.map((el) => {
    const tag = el.tagName.toLowerCase();
    const cs = getComputedStyle(el);
    const liveSrc = el instanceof HTMLImageElement ? el.currentSrc || el.src : null;
    return {
      tag,
      visible: isElementTrulyVisible(el),
      isExtensionHost: isExtensionElement(el),
      opaqueBg: isOpaqueBackground(cs.backgroundColor),
      isRoot: el === document.body || el === document.documentElement,
      imageUrl: isValidImageUrl(liveSrc) ? liveSrc : null,
      bgImageUrl: extractCssBackgroundUrl(cs.backgroundImage),
    };
  });
  return pickVisibleImageFromStack(candidates);
}
