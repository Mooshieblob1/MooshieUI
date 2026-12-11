import {
  DEFAULT_BOORU_OPTIONS,
  detectBooruSite,
  scrapeBooruDom,
  selectBooruTags,
  type BooruSelectOptions,
} from "../../parsers/booru.ts";
import type { BgMessage, ExtensionSettings } from "../../shared/types.ts";
import { ext } from "../../shared/webext.ts";
import { createShadowHost, el, makeSparkIcon } from "../dom.ts";
import { showToast } from "../toast.ts";

const BOORU_CSS = `
  :host { all: initial; }
  .bar {
    position: fixed;
    right: 16px;
    top: 16px;
    z-index: 2147483641;
    width: 300px;
    background: rgba(15, 16, 22, 0.94);
    border: 1px solid rgba(99, 102, 241, 0.45);
    border-radius: 12px;
    color: #f4f4f5;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.5);
    backdrop-filter: blur(8px);
    padding: 10px 12px;
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    font-size: 12px;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-weight: 700;
    margin-bottom: 8px;
  }
  .title { display: inline-flex; align-items: center; gap: 5px; }
  .toggle {
    background: transparent;
    border: none;
    color: #a1a1aa;
    cursor: pointer;
    font-size: 12px;
  }
  .toggle:hover { color: #fff; }
  .groups {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 10px;
    margin-bottom: 8px;
    font-size: 11px;
    color: #d4d4d8;
  }
  label { display: inline-flex; align-items: center; gap: 4px; cursor: pointer; }
  .actions { display: flex; flex-wrap: wrap; gap: 6px; }
  .btn {
    border: 1px solid rgba(99, 102, 241, 0.5);
    background: rgba(79, 70, 229, 0.9);
    color: #fff;
    border-radius: 7px;
    padding: 4px 8px;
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

export class BooruBarController {
  private settings: ExtensionSettings;
  private host: HTMLDivElement | null = null;
  private options: BooruSelectOptions = { ...DEFAULT_BOORU_OPTIONS };

  constructor(settings: ExtensionSettings) {
    this.settings = settings;
  }

  start(): void {
    this.stop();
    if (!this.settings.booruBarEnabled) return;
    const site = detectBooruSite(location.href);
    if (!site) return;

    const groups = scrapeBooruDom(document, site);
    const total =
      groups.artist.length +
      groups.character.length +
      groups.copyright.length +
      groups.general.length +
      groups.meta.length;
    if (total === 0) return;

    const { host, shadow } = createShadowHost("mooshieui-ext-booru-bar", BOORU_CSS);
    this.host = host;

    let collapsed = false;
    const bodyWrap = el("div");
    const collapseBtn = el("button", { className: "toggle", type: "button", text: "Hide" });
    collapseBtn.onclick = () => {
      collapsed = !collapsed;
      bodyWrap.style.display = collapsed ? "none" : "block";
      collapseBtn.textContent = collapsed ? "Show" : "Hide";
    };

    const titleEl = el("span", { className: "title", text: `MooshieUI Tags (${total})` }, [
      makeSparkIcon(),
    ]);
    titleEl.insertBefore(titleEl.lastChild!, titleEl.firstChild);

    const bar = el("div", { className: "bar" }, [
      el("div", { className: "head" }, [titleEl, collapseBtn]),
      bodyWrap,
    ]);

    const checkboxes: Array<{ key: keyof BooruSelectOptions; label: string; count: number }> = [
      { key: "includeArtist", label: "Artist", count: groups.artist.length },
      { key: "includeCharacter", label: "Char", count: groups.character.length },
      { key: "includeCopyright", label: "Series", count: groups.copyright.length },
      { key: "includeGeneral", label: "General", count: groups.general.length },
      { key: "includeMeta", label: "Meta", count: groups.meta.length },
    ];

    const groupsRow = el("div", { className: "groups" });
    for (const item of checkboxes) {
      if (item.count === 0) continue;
      const input = el("input", { type: "checkbox" });
      input.checked = this.options[item.key];
      input.onchange = () => {
        this.options[item.key] = input.checked;
      };
      groupsRow.appendChild(
        el("label", undefined, [input, `${item.label} (${item.count})`]),
      );
    }
    bodyWrap.appendChild(groupsRow);

    const chosenTags = () => selectBooruTags(groups, this.options);

    const appendBtn = el("button", {
      className: "btn",
      type: "button",
      text: "Append to Prompt",
    });
    appendBtn.onclick = async () => {
      const tags = chosenTags();
      if (tags.length === 0) {
        showToast("info", "Select at least one tag group");
        return;
      }
      const res = (await ext.runtime.sendMessage({
        type: "SEND_TEXT",
        target: "booru_tags",
        text: tags.join(", "),
        tags,
        sourceUrl: location.href,
      } satisfies BgMessage)) as { ok?: boolean; error?: string };
      showToast(
        res?.ok ? "success" : "error",
        res?.ok ? `Added ${tags.length} booru tags` : "Failed to send booru tags",
        res?.error,
      );
    };

    const replaceBtn = el("button", {
      className: "btn sec",
      type: "button",
      text: "Replace Prompt",
    });
    replaceBtn.onclick = async () => {
      const tags = chosenTags();
      if (tags.length === 0) return;
      const res = (await ext.runtime.sendMessage({
        type: "SEND_TEXT",
        target: "positive_replace",
        text: tags.join(", "),
        sourceUrl: location.href,
      } satisfies BgMessage)) as { ok?: boolean; error?: string };
      showToast(
        res?.ok ? "success" : "error",
        res?.ok ? `Replaced prompt (${tags.length} tags)` : "Failed to send tags",
        res?.error,
      );
    };

    const copyBtn = el("button", { className: "btn sec", type: "button", text: "Copy" });
    copyBtn.onclick = async () => {
      const tags = chosenTags();
      await navigator.clipboard.writeText(tags.join(", ")).catch(() => {});
      showToast("success", `Copied ${tags.length} tags`);
    };

    bodyWrap.appendChild(el("div", { className: "actions" }, [appendBtn, replaceBtn, copyBtn]));
    shadow.appendChild(bar);
  }

  updateSettings(next: ExtensionSettings): void {
    const prev = this.settings.booruBarEnabled;
    this.settings = next;
    if (!next.booruBarEnabled) {
      this.stop();
    } else if (!prev) {
      this.start();
    }
  }

  stop(): void {
    this.host?.remove();
    this.host = null;
  }
}
