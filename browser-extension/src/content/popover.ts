import type { BgMessage, ImageInspectResult, TrustMarkInspectSummary } from "../shared/types.ts";
import { ext } from "../shared/webext.ts";
import { createShadowHost, el } from "./dom.ts";
import { showToast } from "./toast.ts";

const POPOVER_CSS = `
  :host { all: initial; }
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 2147483645;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  }
  .modal {
    width: 100%;
    max-width: 440px;
    max-height: 85vh;
    overflow-y: auto;
    background: #12131a;
    color: #f4f4f5;
    border: 1px solid rgba(99, 102, 241, 0.45);
    border-radius: 14px;
    box-shadow: 0 24px 48px rgba(0, 0, 0, 0.65);
    font-size: 12px;
  }
  .header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 12px 16px;
    border-bottom: 1px solid #27272a;
  }
  .title { font-size: 13px; font-weight: 700; color: #fff; }
  .close {
    background: transparent;
    border: none;
    color: #a1a1aa;
    cursor: pointer;
    font-size: 15px;
    padding: 2px 6px;
  }
  .close:hover { color: #fff; }
  .body { padding: 14px 16px; display: flex; flex-direction: column; gap: 10px; }
  .pills { display: flex; flex-wrap: wrap; gap: 6px; }
  .pill {
    border-radius: 999px;
    padding: 2px 8px;
    font-size: 10px;
    font-weight: 600;
    background: rgba(99, 102, 241, 0.18);
    border: 1px solid rgba(129, 140, 248, 0.35);
    color: #c7d2fe;
  }
  .pill.green {
    background: rgba(16, 185, 129, 0.16);
    border-color: rgba(52, 211, 153, 0.35);
    color: #a7f3d0;
  }
  .label {
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: #a1a1aa;
    margin-bottom: 3px;
  }
  .box {
    background: #090a0f;
    border: 1px solid #27272a;
    border-radius: 8px;
    padding: 8px 10px;
    color: #e4e4e7;
    font-size: 11px;
    line-height: 1.45;
    max-height: 120px;
    overflow-y: auto;
    white-space: pre-wrap;
    word-break: break-word;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 10px;
  }
  .kv { background: #181922; border-radius: 7px; padding: 6px 8px; }
  .kv-v { font-size: 11px; color: #f4f4f5; word-break: break-word; }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding-top: 6px;
    border-top: 1px solid #27272a;
  }
  .btn {
    border: 1px solid rgba(99, 102, 241, 0.5);
    background: rgba(79, 70, 229, 0.9);
    color: #fff;
    border-radius: 8px;
    padding: 6px 10px;
    font-size: 11px;
    font-weight: 600;
    cursor: pointer;
    text-decoration: none;
  }
  .btn:hover { background: rgba(99, 102, 241, 1); }
  .btn.sec {
    background: #27272a;
    border-color: #3f3f46;
    color: #e4e4e7;
  }
  .btn.sec:hover { background: #3f3f46; }
  .banner {
    background: rgba(16, 185, 129, 0.14);
    border: 1px solid rgba(52, 211, 153, 0.42);
    border-radius: 10px;
    padding: 8px 10px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    color: #d1fae5;
    font-size: 11px;
  }
`;

export function openInspectPopover(info: ImageInspectResult): void {
  const { host, shadow } = createShadowHost("mooshieui-ext-popover-host", POPOVER_CSS);
  const close = () => host.remove();

  const backdrop = el("div", { className: "backdrop" });
  backdrop.onclick = (e) => {
    if (e.target === backdrop) close();
  };

  const closeBtn = el("button", { className: "close", type: "button", text: "x" });
  closeBtn.onclick = close;

  const titleText = info.isMooshieUi
    ? `MooshieUI${info.mooshieVersion ? ` v${info.mooshieVersion}` : ""}`
    : info.recipe?.tool || "AI Image Provenance";

  const modal = el("div", { className: "modal" }, [
    el("div", { className: "header" }, [el("span", { className: "title", text: titleText }), closeBtn]),
  ]);

  const body = el("div", { className: "body" });

  const pills = el("div", { className: "pills" });
  pills.appendChild(el("span", { className: "pill", text: info.format.toUpperCase() }));
  if (info.dimensions) {
    pills.appendChild(
      el("span", { className: "pill", text: `${info.dimensions.width}x${info.dimensions.height}` }),
    );
  }
  if (info.carrier !== "none") {
    pills.appendChild(el("span", { className: "pill green", text: `Carrier: ${info.carrier}` }));
  }
  if (info.stealthFound) {
    pills.appendChild(el("span", { className: "pill green", text: "Stealth Alpha" }));
  }
  if (info.iptcDisclosed) {
    pills.appendChild(
      el("span", {
        className: "pill",
        text: info.iptcSourceType ? `IPTC: ${info.iptcSourceType}` : "IPTC AI Disclosed",
      }),
    );
  }
  if (info.c2paPresent) {
    pills.appendChild(el("span", { className: "pill", text: "C2PA" }));
  }
  const tmSlot = el("span");
  const renderTmPill = (tm?: TrustMarkInspectSummary | null) => {
    tmSlot.replaceChildren();
    if (!tm) return;
    if (tm.status === "mooshieui") {
      tmSlot.appendChild(
        el("span", {
          className: "pill green",
          text: tm.mooshieIdHex ? `TrustMark: MooshieUI (${tm.mooshieIdHex})` : "TrustMark: MooshieUI",
        }),
      );
    } else if (tm.status === "third_party") {
      tmSlot.appendChild(
        el("span", {
          className: "pill",
          text: tm.version ? `TrustMark (${tm.version})` : "Adobe TrustMark",
        }),
      );
    } else {
      tmSlot.appendChild(el("span", { className: "pill", text: "No TrustMark" }));
    }
  };
  renderTmPill(info.trustmark);
  pills.appendChild(tmSlot);
  body.appendChild(pills);

  const gallerySlot = el("div");
  const renderGalleryBanner = (filename?: string | null) => {
    gallerySlot.replaceChildren();
    if (!filename) return;
    const openBtn = el("button", { className: "btn", type: "button", text: "Open in Gallery" });
    openBtn.onclick = async () => {
      openBtn.disabled = true;
      await ext.runtime.sendMessage({
        type: "REVEAL_GALLERY",
        filename,
      } satisfies BgMessage);
      close();
    };
    gallerySlot.appendChild(
      el("div", { className: "banner" }, [
        el("span", { text: `In your MooshieUI Gallery: ${filename}` }),
        openBtn,
      ]),
    );
  };
  renderGalleryBanner(info.galleryFilename);
  body.appendChild(gallerySlot);

  const rec = info.recipe;
  if (rec?.positivePrompt) {
    body.appendChild(
      el("div", undefined, [
        el("div", { className: "label", text: "Positive Prompt" }),
        el("div", { className: "box", text: rec.positivePrompt }),
      ]),
    );
  }
  if (rec?.negativePrompt) {
    body.appendChild(
      el("div", undefined, [
        el("div", { className: "label", text: "Negative Prompt" }),
        el("div", { className: "box", text: rec.negativePrompt }),
      ]),
    );
  }

  const kvPairs: Array<[string, string | undefined]> = [
    ["Model", rec?.model],
    ["Seed", rec?.seed],
    ["Steps", rec?.steps],
    ["CFG", rec?.cfg],
    ["Sampler", rec?.sampler],
    ["Scheduler", rec?.scheduler],
    ["Size", rec?.size],
    [
      "LoRAs",
      rec && rec.loras.length > 0
        ? rec.loras
            .map((l) => (l.modelWeight !== undefined ? `${l.name} (${l.modelWeight})` : l.name))
            .join(", ")
        : undefined,
    ],
  ];
  const visibleKv = kvPairs.filter((pair): pair is [string, string] => !!pair[1]);
  if (visibleKv.length > 0) {
    const grid = el("div", { className: "grid" });
    for (const [k, v] of visibleKv) {
      grid.appendChild(
        el("div", { className: "kv" }, [
          el("div", { className: "label", text: k }),
          el("div", { className: "kv-v", text: v }),
        ]),
      );
    }
    body.appendChild(grid);
  }

  const actions = el("div", { className: "actions" });

  const loadBtn = el("button", { className: "btn", type: "button", text: "Load Recipe" });
  loadBtn.onclick = async () => {
    loadBtn.disabled = true;
    await ext.runtime.sendMessage({
      type: "SEND_IMAGE_URL",
      url: info.url,
      target: "metadata",
      focus: true,
    } satisfies BgMessage);
    close();
  };
  actions.appendChild(loadBtn);

  const sendBtn = el("button", { className: "btn sec", type: "button", text: "Send to MooshieUI..." });
  sendBtn.onclick = async () => {
    sendBtn.disabled = true;
    await ext.runtime.sendMessage({
      type: "SEND_IMAGE_URL",
      url: info.url,
      target: "picker",
      focus: true,
    } satisfies BgMessage);
    close();
  };
  actions.appendChild(sendBtn);

  if (rec?.positivePrompt) {
    const copyBtn = el("button", { className: "btn sec", type: "button", text: "Copy Prompt" });
    copyBtn.onclick = async () => {
      await navigator.clipboard.writeText(rec.positivePrompt ?? "").catch(() => {});
      showToast("success", "Prompt copied to clipboard");
    };
    actions.appendChild(copyBtn);
  }

  const galleryBtn = el("button", { className: "btn sec", type: "button", text: "Find in Gallery" });
  galleryBtn.onclick = async () => {
    galleryBtn.disabled = true;
    await ext.runtime.sendMessage({
      type: "LOOKUP_GALLERY_URL",
      url: info.url,
    } satisfies BgMessage);
    close();
  };
  actions.appendChild(galleryBtn);

  const scanTmBtn = el("button", {
    className: "btn sec",
    type: "button",
    text: info.trustmark ? "Rescan Watermark" : "Scan Watermark",
  });
  scanTmBtn.onclick = async () => {
    scanTmBtn.disabled = true;
    scanTmBtn.textContent = "Scanning...";
    try {
      const resp = (await ext.runtime.sendMessage({
        type: "SCAN_TRUSTMARK_URL",
        url: info.url,
      } satisfies BgMessage)) as {
        ok?: boolean;
        result?: TrustMarkInspectSummary;
        galleryFilename?: string | null;
        error?: string;
      };
      if (resp?.ok && resp.result) {
        renderTmPill(resp.result);
        renderGalleryBanner(resp.galleryFilename ?? null);
        scanTmBtn.textContent = "Rescan Watermark";
      } else {
        showToast("error", "TrustMark scan failed", resp?.error);
        scanTmBtn.textContent = "Scan Watermark";
      }
    } finally {
      scanTmBtn.disabled = false;
    }
  };
  actions.appendChild(scanTmBtn);

  const verifyLink = el("a", {
    className: "btn sec",
    text: "Open mooshieui.com/verify",
    href: "https://mooshieui.com/verify",
    target: "_blank",
    rel: "noopener noreferrer",
  });
  actions.appendChild(verifyLink);

  body.appendChild(actions);
  modal.appendChild(body);
  backdrop.appendChild(modal);
  shadow.appendChild(backdrop);
}
