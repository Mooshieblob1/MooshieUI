/**
 * Safe DOM element builders for isolated Shadow DOM UI (never uses innerHTML
 * with dynamic strings, keeping untrusted page/image metadata XSS-safe).
 */

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs?: {
    className?: string;
    text?: string;
    title?: string;
    type?: string;
    href?: string;
    target?: string;
    rel?: string;
  },
  children?: Array<Node | string | null | undefined>,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (attrs?.className) node.className = attrs.className;
  if (attrs?.text !== undefined) node.textContent = attrs.text;
  if (attrs?.title) node.title = attrs.title;
  if (attrs?.type && "type" in node) {
    (node as HTMLButtonElement | HTMLInputElement).type = attrs.type;
  }
  if (attrs?.href && node instanceof HTMLAnchorElement) {
    node.href = attrs.href;
  }
  if (attrs?.target && node instanceof HTMLAnchorElement) {
    node.target = attrs.target;
  }
  if (attrs?.rel && node instanceof HTMLAnchorElement) {
    node.rel = attrs.rel;
  }
  if (children) {
    for (const child of children) {
      if (child == null) continue;
      node.append(typeof child === "string" ? document.createTextNode(child) : child);
    }
  }
  return node;
}

export function createShadowHost(id: string, cssText: string): {
  host: HTMLDivElement;
  shadow: ShadowRoot;
} {
  const existing = document.getElementById(id);
  if (existing) existing.remove();

  const host = document.createElement("div");
  host.id = id;
  host.style.all = "initial";
  const shadow = host.attachShadow({ mode: "open" });
  const style = document.createElement("style");
  style.textContent = cssText;
  shadow.appendChild(style);
  (document.documentElement || document.body).appendChild(host);
  return { host, shadow };
}

export function makeSparkIcon(): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", "12");
  svg.setAttribute("height", "12");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2.2");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  const path = document.createElementNS(ns, "path");
  path.setAttribute(
    "d",
    "M12 3l2.1 5.9L20 11l-5.9 2.1L12 19l-2.1-5.9L4 11l5.9-2.1L12 3z",
  );
  svg.appendChild(path);
  return svg;
}
