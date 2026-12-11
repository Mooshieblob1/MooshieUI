import { parseCivitaiPageUrl, parseHuggingFaceUrl } from "../../parsers/civitai.ts";
import type {
  BgMessage,
  BridgeModelCheckResponse,
  ExtensionSettings,
} from "../../shared/types.ts";
import { ext } from "../../shared/webext.ts";
import { createShadowHost, el, makeSparkIcon } from "../dom.ts";
import { showToast } from "../toast.ts";

const PILL_CSS = `
  :host { all: initial; }
  .pill-wrap {
    position: fixed;
    left: 16px;
    bottom: 16px;
    z-index: 2147483642;
    display: flex;
    align-items: center;
    gap: 8px;
    background: rgba(15, 16, 22, 0.94);
    border: 1px solid rgba(99, 102, 241, 0.5);
    color: #f4f4f5;
    padding: 8px 12px;
    border-radius: 12px;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.5);
    backdrop-filter: blur(8px);
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    font-size: 12px;
  }
  .btn {
    border: 1px solid rgba(99, 102, 241, 0.55);
    background: rgba(79, 70, 229, 0.92);
    color: #fff;
    border-radius: 8px;
    padding: 5px 10px;
    font-size: 11px;
    font-weight: 700;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .btn:hover { background: rgba(99, 102, 241, 1); }
  .btn:disabled { opacity: 0.6; cursor: default; }
  .installed {
    border: 1px solid rgba(52, 211, 153, 0.45);
    background: rgba(16, 185, 129, 0.16);
    color: #a7f3d0;
    border-radius: 999px;
    padding: 3px 9px;
    font-size: 11px;
    font-weight: 700;
  }
  .meta { color: #a1a1aa; font-size: 11px; max-width: 190px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  select {
    background: #181922;
    color: #e4e4e7;
    border: 1px solid #3f3f46;
    border-radius: 7px;
    padding: 4px 6px;
    font-size: 11px;
  }
`;

const MODEL_CATEGORIES = [
  "checkpoints",
  "loras",
  "vae",
  "controlnet",
  "embeddings",
  "diffusion_models",
  "text_encoders",
  "upscale_models",
  "latent_upscale_models",
];

export class ModelSitesController {
  private settings: ExtensionSettings;
  private host: HTMLDivElement | null = null;
  private lastUrl = "";
  private pollTimer: ReturnType<typeof setInterval> | null = null;

  constructor(settings: ExtensionSettings) {
    this.settings = settings;
  }

  start(): void {
    this.stop();
    if (!this.settings.civitaiButtonsEnabled) return;
    void this.evaluateUrl();
    // CivitAI & Hugging Face use client-side SPA navigation.
    this.pollTimer = setInterval(() => {
      if (location.href !== this.lastUrl) {
        void this.evaluateUrl();
      }
    }, 1000);
  }

  updateSettings(next: ExtensionSettings): void {
    const prev = this.settings.civitaiButtonsEnabled;
    this.settings = next;
    if (!next.civitaiButtonsEnabled) {
      this.stop();
    } else if (!prev) {
      this.start();
    }
  }

  stop(): void {
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
      this.pollTimer = null;
    }
    this.lastUrl = "";
    this.host?.remove();
    this.host = null;
  }

  private async evaluateUrl(): Promise<void> {
    this.lastUrl = location.href;
    this.host?.remove();
    this.host = null;

    if (!this.settings.civitaiButtonsEnabled) return;

    const civit = parseCivitaiPageUrl(location.href);
    if (civit) {
      await this.renderCivitAiPill(civit.modelId, civit.versionId);
      return;
    }

    const hf = parseHuggingFaceUrl(location.href);
    if (hf) {
      await this.renderHfPill(hf);
    }
  }

  private async renderCivitAiPill(modelId: number, versionId: number | null): Promise<void> {
    let checkRes: BridgeModelCheckResponse | null = null;
    try {
      const resp = (await ext.runtime.sendMessage({
        type: "CHECK_MODELS",
        civitaiModelId: modelId,
        civitaiVersionId: versionId ?? undefined,
      } satisfies BgMessage)) as { ok?: boolean; data?: BridgeModelCheckResponse } | BridgeModelCheckResponse;
      if (resp && "ok" in resp && resp.ok && resp.data) checkRes = resp.data;
      else if (resp && "installed" in resp) checkRes = resp;
    } catch {
      checkRes = null;
    }

    if (location.href !== this.lastUrl) return;

    const { host, shadow } = createShadowHost("mooshieui-ext-model-pill", PILL_CSS);
    this.host = host;

    const wrap = el("div", { className: "pill-wrap" });
    if (checkRes?.installed && checkRes.matches.length > 0) {
      const first = checkRes.matches[0];
      wrap.appendChild(
        el("span", { className: "installed", text: `Already Installed (${first.category})` }),
      );
    }

    const btn = el(
      "button",
      { className: "btn", type: "button", text: "Download to MooshieUI" },
      [makeSparkIcon()],
    );
    btn.insertBefore(btn.lastChild!, btn.firstChild);
    btn.onclick = async () => {
      btn.disabled = true;
      btn.textContent = "Starting...";
      const res = (await ext.runtime.sendMessage({
        type: "DOWNLOAD_MODEL",
        source: "civitai",
        civitaiModelId: modelId,
        civitaiVersionId: versionId ?? undefined,
      } satisfies BgMessage)) as {
        ok?: boolean;
        error?: string;
        data?: { filename: string; category: string; status: string };
      };
      if (res?.ok && res.data) {
        showToast(
          "success",
          `MooshieUI: ${res.data.filename}`,
          `${res.data.status} -> ${res.data.category}`,
        );
        btn.textContent = res.data.status === "downloading" ? "Downloading..." : "Installed";
      } else {
        showToast("error", "Model download failed", res?.error);
        btn.disabled = false;
        btn.textContent = "Download to MooshieUI";
      }
    };

    wrap.appendChild(btn);
    wrap.appendChild(
      el("span", {
        className: "meta",
        text: versionId ? `Model #${modelId} v${versionId}` : `Model #${modelId}`,
      }),
    );
    shadow.appendChild(wrap);
  }

  private async renderHfPill(
    hf: NonNullable<ReturnType<typeof parseHuggingFaceUrl>>,
  ): Promise<void> {
    let checkRes: BridgeModelCheckResponse | null = null;
    try {
      const resp = (await ext.runtime.sendMessage({
        type: "CHECK_MODELS",
        filenames: [hf.filename],
      } satisfies BgMessage)) as { ok?: boolean; data?: BridgeModelCheckResponse } | BridgeModelCheckResponse;
      if (resp && "ok" in resp && resp.ok && resp.data) checkRes = resp.data;
      else if (resp && "installed" in resp) checkRes = resp;
    } catch {
      checkRes = null;
    }

    if (location.href !== this.lastUrl) return;

    const { host, shadow } = createShadowHost("mooshieui-ext-model-pill", PILL_CSS);
    this.host = host;

    const wrap = el("div", { className: "pill-wrap" });
    if (checkRes?.installed && checkRes.matches.length > 0) {
      wrap.appendChild(
        el("span", {
          className: "installed",
          text: `Already Installed (${checkRes.matches[0].category})`,
        }),
      );
    }

    const select = el("select");
    for (const cat of MODEL_CATEGORIES) {
      const opt = el("option", { text: cat });
      opt.value = cat;
      if (cat === hf.category) opt.selected = true;
      select.appendChild(opt);
    }

    const btn = el(
      "button",
      { className: "btn", type: "button", text: "Send to MooshieUI" },
      [makeSparkIcon()],
    );
    btn.insertBefore(btn.lastChild!, btn.firstChild);
    btn.onclick = async () => {
      btn.disabled = true;
      btn.textContent = "Starting...";
      const res = (await ext.runtime.sendMessage({
        type: "DOWNLOAD_MODEL",
        source: "huggingface",
        hfRepo: hf.hfRepo,
        hfPath: hf.hfPath,
        filename: hf.filename,
        category: select.value,
      } satisfies BgMessage)) as {
        ok?: boolean;
        error?: string;
        data?: { filename: string; category: string; status: string };
      };
      if (res?.ok && res.data) {
        showToast(
          "success",
          `MooshieUI: ${res.data.filename}`,
          `${res.data.status} -> ${res.data.category}`,
        );
        btn.textContent = res.data.status === "downloading" ? "Downloading..." : "Installed";
      } else {
        showToast("error", "Model download failed", res?.error);
        btn.disabled = false;
        btn.textContent = "Send to MooshieUI";
      }
    };

    wrap.appendChild(el("span", { className: "meta", text: hf.filename }));
    wrap.appendChild(select);
    wrap.appendChild(btn);
    shadow.appendChild(wrap);
  }
}
