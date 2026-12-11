import type { BgMessage, ContentMessage } from "../shared/types.ts";
import { ext } from "../shared/webext.ts";
import { createShadowHost, el } from "./dom.ts";

const TOAST_CSS = `
  :host { all: initial; }
  .stack {
    position: fixed;
    right: 16px;
    bottom: 16px;
    z-index: 2147483646;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 340px;
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  }
  .card {
    background: rgba(15, 16, 22, 0.96);
    color: #f4f4f5;
    border: 1px solid rgba(99, 102, 241, 0.35);
    border-radius: 12px;
    padding: 10px 12px;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.45);
    backdrop-filter: blur(8px);
    font-size: 12px;
    line-height: 1.4;
  }
  .card.success { border-color: rgba(52, 211, 153, 0.45); }
  .card.error { border-color: rgba(248, 113, 113, 0.55); }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-weight: 600;
    color: #fff;
  }
  .detail {
    margin-top: 3px;
    color: #a1a1aa;
    font-size: 11px;
    word-break: break-word;
  }
  .close {
    background: transparent;
    border: none;
    color: #a1a1aa;
    cursor: pointer;
    font-size: 14px;
    padding: 0 4px;
    line-height: 1;
  }
  .close:hover { color: #fff; }
  .chips {
    margin-top: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    max-height: 140px;
    overflow-y: auto;
  }
  .chip {
    background: rgba(39, 39, 42, 0.95);
    border: 1px solid rgba(63, 63, 70, 0.85);
    color: #e4e4e7;
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 11px;
    cursor: pointer;
  }
  .chip.artist { border-color: rgba(251, 191, 36, 0.5); color: #fde68a; }
  .chip.char { border-color: rgba(52, 211, 153, 0.5); color: #a7f3d0; }
  .actions {
    margin-top: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .btn {
    border: 1px solid rgba(99, 102, 241, 0.45);
    background: rgba(79, 70, 229, 0.85);
    color: #fff;
    border-radius: 7px;
    padding: 4px 9px;
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
  }
  .btn:hover { background: rgba(99, 102, 241, 0.95); }
  .btn.secondary {
    background: rgba(39, 39, 42, 0.9);
    border-color: rgba(82, 82, 91, 0.85);
    color: #e4e4e7;
  }
  .btn.secondary:hover { background: rgba(63, 63, 70, 0.9); }
`;

let stackEl: HTMLDivElement | null = null;

function ensureStack(): HTMLDivElement {
  if (stackEl && stackEl.isConnected) return stackEl;
  const { shadow } = createShadowHost("mooshieui-ext-toast-host", TOAST_CSS);
  const stack = el("div", { className: "stack" });
  shadow.appendChild(stack);
  stackEl = stack;
  return stack;
}

export function showToast(
  level: "info" | "success" | "error",
  title: string,
  detail?: string,
  durationMs = 4200,
): void {
  const stack = ensureStack();
  const card = el("div", { className: `card ${level}` });
  const closeBtn = el("button", { className: "close", type: "button", text: "x" });
  closeBtn.onclick = () => card.remove();
  card.appendChild(el("div", { className: "head" }, [el("span", { text: title }), closeBtn]));
  if (detail) {
    card.appendChild(el("div", { className: "detail", text: detail }));
  }
  stack.appendChild(card);
  if (durationMs > 0) {
    setTimeout(() => card.remove(), durationMs);
  }
}

export function showTagResultToast(
  payload: Extract<ContentMessage, { type: "SHOW_TAG_RESULT" }>,
): void {
  const stack = ensureStack();
  const card = el("div", { className: "card success" });
  const closeBtn = el("button", { className: "close", type: "button", text: "x" });
  closeBtn.onclick = () => card.remove();
  card.appendChild(
    el("div", { className: "head" }, [el("span", { text: "MooshieUI Tags" }), closeBtn]),
  );

  const selected = new Set<string>([
    ...payload.artistTags,
    ...payload.characterTags,
    ...payload.generalTags,
  ]);
  const chips = el("div", { className: "chips" });

  const addGroup = (tags: string[], cls: string) => {
    for (const tag of tags) {
      const btn = el("button", { className: `chip ${cls}`, type: "button", text: tag });
      btn.onclick = () => {
        if (selected.has(tag)) {
          selected.delete(tag);
          btn.style.opacity = "0.4";
        } else {
          selected.add(tag);
          btn.style.opacity = "1";
        }
      };
      chips.appendChild(btn);
    }
  };

  addGroup(payload.artistTags, "artist");
  addGroup(payload.characterTags, "char");
  addGroup(payload.generalTags, "");
  if (chips.childElementCount > 0) {
    card.appendChild(chips);
  } else {
    card.appendChild(el("div", { className: "detail", text: "No tags above threshold." }));
  }

  const currentPrompt = () => Array.from(selected).join(", ");

  const copyBtn = el("button", { className: "btn secondary", type: "button", text: "Copy" });
  copyBtn.onclick = async () => {
    await navigator.clipboard.writeText(currentPrompt()).catch(() => {});
    copyBtn.textContent = "Copied";
  };

  const appendBtn = el("button", { className: "btn", type: "button", text: "Append Prompt" });
  appendBtn.onclick = async () => {
    await ext.runtime.sendMessage({
      type: "SEND_TEXT",
      target: "positive_append",
      text: currentPrompt(),
    } satisfies BgMessage);
    card.remove();
  };

  const replaceBtn = el("button", {
    className: "btn secondary",
    type: "button",
    text: "Replace Prompt",
  });
  replaceBtn.onclick = async () => {
    await ext.runtime.sendMessage({
      type: "SEND_TEXT",
      target: "positive_replace",
      text: currentPrompt(),
    } satisfies BgMessage);
    card.remove();
  };

  card.appendChild(el("div", { className: "actions" }, [appendBtn, replaceBtn, copyBtn]));
  stack.appendChild(card);
}

export function showGalleryMatchToast(
  payload: Extract<ContentMessage, { type: "SHOW_GALLERY_MATCH" }>,
): void {
  if (!payload.found || !payload.filename) {
    showToast("info", "Not found in your MooshieUI Gallery", "No matching TrustMark ID or visual fingerprint found.");
    return;
  }

  const stack = ensureStack();
  const card = el("div", { className: "card success" });
  const closeBtn = el("button", { className: "close", type: "button", text: "x" });
  closeBtn.onclick = () => card.remove();
  card.appendChild(
    el("div", { className: "head" }, [el("span", { text: "Original found in Gallery" }), closeBtn]),
  );

  const infoParts = [payload.filename];
  if (payload.matchSource) infoParts.push(`via ${payload.matchSource}`);
  if (payload.watermarkIdHex) infoParts.push(payload.watermarkIdHex);
  card.appendChild(el("div", { className: "detail", text: infoParts.join(" | ") }));

  const revealBtn = el("button", {
    className: "btn",
    type: "button",
    text: "Open in MooshieUI Gallery",
  });
  revealBtn.onclick = async () => {
    await ext.runtime.sendMessage({
      type: "REVEAL_GALLERY",
      filename: payload.filename!,
    } satisfies BgMessage);
    card.remove();
  };
  card.appendChild(el("div", { className: "actions" }, [revealBtn]));
  stack.appendChild(card);
}

export function showTrustMarkResultToast(
  payload: Extract<ContentMessage, { type: "SHOW_TRUSTMARK_RESULT" }>,
): void {
  const { result, galleryFilename } = payload;
  if (result.status === "none") {
    showToast("info", "No invisible TrustMark watermark found");
    return;
  }

  const stack = ensureStack();
  const card = el("div", { className: "card success" });
  const closeBtn = el("button", { className: "close", type: "button", text: "x" });
  closeBtn.onclick = () => card.remove();

  const title =
    result.status === "mooshieui"
      ? "MooshieUI Invisible Watermark Detected"
      : "Adobe TrustMark Watermark Detected";
  card.appendChild(el("div", { className: "head" }, [el("span", { text: title }), closeBtn]));

  const parts: string[] = [];
  if (result.mooshieIdHex) parts.push(`ID ${result.mooshieIdHex}`);
  if (result.version) parts.push(result.version);
  if (galleryFilename) parts.push(`In Gallery: ${galleryFilename}`);
  if (parts.length > 0) {
    card.appendChild(el("div", { className: "detail", text: parts.join(" | ") }));
  }

  if (galleryFilename) {
    const revealBtn = el("button", {
      className: "btn",
      type: "button",
      text: "Open in MooshieUI Gallery",
    });
    revealBtn.onclick = async () => {
      await ext.runtime.sendMessage({
        type: "REVEAL_GALLERY",
        filename: galleryFilename,
      } satisfies BgMessage);
      card.remove();
    };
    card.appendChild(el("div", { className: "actions" }, [revealBtn]));
  }
  stack.appendChild(card);
}
