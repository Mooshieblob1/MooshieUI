import { bytesToBase64 } from "../shared/bytes.ts";
import type { BgMessage, ExtensionImageTarget } from "../shared/types.ts";
import { ext } from "../shared/webext.ts";
import { createShadowHost, el } from "./dom.ts";
import { showToast } from "./toast.ts";

const SNIP_CSS = `
  :host { all: initial; }
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 2147483647;
    cursor: crosshair;
    user-select: none;
    background: rgba(8, 10, 16, 0.42);
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  }
  .hint {
    position: fixed;
    top: 16px;
    left: 50%;
    transform: translateX(-50%);
    background: rgba(15, 16, 22, 0.92);
    border: 1px solid rgba(99, 102, 241, 0.5);
    color: #f4f4f5;
    padding: 6px 12px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 600;
    pointer-events: none;
  }
  .selection {
    position: fixed;
    border: 2px solid #818cf8;
    background: rgba(99, 102, 241, 0.14);
    box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.45);
    pointer-events: none;
  }
  .dims {
    position: fixed;
    background: #181922;
    color: #e4e4e7;
    border: 1px solid #3f3f46;
    border-radius: 6px;
    padding: 2px 6px;
    font-size: 11px;
    font-weight: 600;
    pointer-events: none;
  }
  .bar {
    position: fixed;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    background: rgba(15, 16, 22, 0.96);
    border: 1px solid rgba(99, 102, 241, 0.45);
    border-radius: 10px;
    padding: 8px;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.55);
  }
  .btn {
    border: 1px solid rgba(99, 102, 241, 0.45);
    background: rgba(79, 70, 229, 0.9);
    color: #fff;
    border-radius: 7px;
    padding: 5px 9px;
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
  }
  .btn:hover { background: rgba(99, 102, 241, 1); }
  .btn.sec {
    background: #27272a;
    border-color: #3f3f46;
    color: #e4e4e7;
  }
  .btn.sec:hover { background: #3f3f46; }
`;

interface CropRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

const SNIP_ACTIONS: ReadonlyArray<{
  kind: "import" | "tag";
  target?: ExtensionImageTarget;
  label: string;
  primary?: boolean;
}> = [
  { kind: "import", target: "picker", label: "Choose...", primary: true },
  { kind: "import", target: "img2img", label: "Img2Img" },
  { kind: "import", target: "edit", label: "Edit" },
  { kind: "import", target: "inpaint", label: "Inpaint" },
  { kind: "import", target: "reference", label: "Reference" },
  { kind: "tag", label: "Tag" },
];

async function cropScreenshotToBase64(screenshotDataUrl: string, rect: CropRect): Promise<string> {
  const img = new Image();
  await new Promise<void>((resolve, reject) => {
    img.onload = () => resolve();
    img.onerror = () => reject(new Error("Failed to decode captured tab image"));
    img.src = screenshotDataUrl;
  });

  const scaleX = img.naturalWidth / Math.max(1, window.innerWidth);
  const scaleY = img.naturalHeight / Math.max(1, window.innerHeight);

  const sx = Math.max(0, Math.round(rect.x * scaleX));
  const sy = Math.max(0, Math.round(rect.y * scaleY));
  const sw = Math.max(1, Math.min(img.naturalWidth - sx, Math.round(rect.width * scaleX)));
  const sh = Math.max(1, Math.min(img.naturalHeight - sy, Math.round(rect.height * scaleY)));

  const canvas = document.createElement("canvas");
  canvas.width = sw;
  canvas.height = sh;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas context unavailable");
  ctx.drawImage(img, sx, sy, sw, sh, 0, 0, sw, sh);

  const blob = await new Promise<Blob>((resolve, reject) => {
    canvas.toBlob((b) => (b ? resolve(b) : reject(new Error("PNG crop failed"))), "image/png");
  });
  return bytesToBase64(new Uint8Array(await blob.arrayBuffer()));
}

export function openRegionSnip(screenshotDataUrl: string): void {
  const { host, shadow } = createShadowHost("mooshieui-ext-snip-host", SNIP_CSS);
  const overlay = el("div", { className: "overlay" });
  const hint = el("div", {
    className: "hint",
    text: "Drag to select region to send to MooshieUI (Esc to cancel)",
  });
  overlay.appendChild(hint);

  let startX = 0;
  let startY = 0;
  let dragging = false;
  let selectionEl: HTMLDivElement | null = null;
  let dimsEl: HTMLDivElement | null = null;
  let barEl: HTMLDivElement | null = null;

  const cleanup = () => {
    window.removeEventListener("keydown", onKeyDown, true);
    host.remove();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      cleanup();
    }
  };
  window.addEventListener("keydown", onKeyDown, true);

  const updateBox = (rect: CropRect) => {
    if (!selectionEl) {
      selectionEl = el("div", { className: "selection" });
      overlay.appendChild(selectionEl);
    }
    if (!dimsEl) {
      dimsEl = el("div", { className: "dims" });
      overlay.appendChild(dimsEl);
    }
    selectionEl.style.left = `${rect.x}px`;
    selectionEl.style.top = `${rect.y}px`;
    selectionEl.style.width = `${rect.width}px`;
    selectionEl.style.height = `${rect.height}px`;

    dimsEl.textContent = `${Math.round(rect.width)} x ${Math.round(rect.height)}`;
    dimsEl.style.left = `${rect.x}px`;
    dimsEl.style.top = `${Math.max(8, rect.y - 24)}px`;
  };

  const showActionBar = (rect: CropRect) => {
    barEl?.remove();
    barEl = el("div", { className: "bar" });
    barEl.style.left = `${Math.min(window.innerWidth - 360, Math.max(12, rect.x))}px`;
    barEl.style.top = `${Math.min(window.innerHeight - 56, rect.y + rect.height + 10)}px`;
    barEl.addEventListener("pointerdown", (e) => e.stopPropagation());

    for (const action of SNIP_ACTIONS) {
      const btn = el("button", {
        className: action.primary ? "btn" : "btn sec",
        type: "button",
        text: action.label,
      });
      btn.onclick = async () => {
        btn.disabled = true;
        try {
          const base64 = await cropScreenshotToBase64(screenshotDataUrl, rect);
          cleanup();
          if (action.kind === "tag") {
            const res = (await ext.runtime.sendMessage({
              type: "INTERROGATE_BASE64",
              imageBase64: base64,
            } satisfies BgMessage)) as { ok?: boolean; error?: string };
            if (!res?.ok) {
              showToast("error", "Tagging failed", res?.error);
            }
          } else if (action.target) {
            const res = (await ext.runtime.sendMessage({
              type: "SEND_IMAGE_BASE64",
              imageBase64: base64,
              filename: `snip_${Date.now()}.png`,
              mimeType: "image/png",
              target: action.target,
              sourceUrl: location.href,
              pageTitle: document.title,
            } satisfies BgMessage)) as { ok?: boolean; error?: string };
            if (res?.ok) {
              showToast("success", "Sent cropped region to MooshieUI");
            } else {
              showToast("error", "Import failed", res?.error);
            }
          }
        } catch (err) {
          cleanup();
          showToast("error", "Crop failed", err instanceof Error ? err.message : String(err));
        }
      };
      barEl.appendChild(btn);
    }

    const cancelBtn = el("button", { className: "btn sec", type: "button", text: "Cancel" });
    cancelBtn.onclick = cleanup;
    barEl.appendChild(cancelBtn);
    overlay.appendChild(barEl);
  };

  overlay.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    barEl?.remove();
    barEl = null;
    dragging = true;
    startX = e.clientX;
    startY = e.clientY;
    updateBox({ x: startX, y: startY, width: 1, height: 1 });
  });

  overlay.addEventListener("pointermove", (e) => {
    if (!dragging) return;
    const x = Math.min(startX, e.clientX);
    const y = Math.min(startY, e.clientY);
    const width = Math.abs(e.clientX - startX);
    const height = Math.abs(e.clientY - startY);
    updateBox({ x, y, width, height });
  });

  overlay.addEventListener("pointerup", (e) => {
    if (!dragging) return;
    dragging = false;
    const x = Math.min(startX, e.clientX);
    const y = Math.min(startY, e.clientY);
    const width = Math.abs(e.clientX - startX);
    const height = Math.abs(e.clientY - startY);
    if (width < 12 || height < 12) {
      return;
    }
    showActionBar({ x, y, width, height });
  });

  shadow.appendChild(overlay);
}
