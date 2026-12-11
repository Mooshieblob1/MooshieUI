import { bridgeClient } from "../shared/bridge.ts";
import { base64ToBytes, bytesToBase64, inferFilenameFromUrl } from "../shared/bytes.ts";
import { loadSettings, saveSettings } from "../shared/storage.ts";
import type {
  BgMessage,
  ContentMessage,
  ExtensionImageTarget,
  ExtensionSettings,
  ExtensionTextTarget,
  ImageInspectResult,
} from "../shared/types.ts";
import { ext, type ContextMenuClickInfo, type WebExtTab } from "../shared/webext.ts";
import { verifyBytes } from "../verify/index.ts";
import { detectFormat } from "../verify/containers.ts";
import { summarizeReport } from "../verify/summarize.ts";

const MAX_FETCH_BYTES = 25 * 1024 * 1024;
const MAX_INSPECT_CACHE = 250;
const QUEUE_ALARM_NAME = "mooshieui-queue-poll";

const IMAGE_TARGETS: ReadonlyArray<{ target: ExtensionImageTarget; label: string }> = [
  { target: "picker", label: "Choose destination..." },
  { target: "metadata", label: "Load Recipe" },
  { target: "img2img", label: "Image to Image" },
  { target: "edit", label: "Image Edit" },
  { target: "inpaint", label: "Inpaint" },
  { target: "outpaint", label: "Outpaint" },
  { target: "controlnet", label: "ControlNet" },
  { target: "reference", label: "Character Reference" },
  { target: "style", label: "Style Reference" },
  { target: "character", label: "Save Character" },
  { target: "video_first_frame", label: "Video Start Frame" },
  { target: "video_last_frame", label: "Video End Frame" },
  { target: "video_reference", label: "Video Reference" },
  { target: "tagger", label: "Interrogator (Tag)" },
  { target: "editor", label: "Image Editor" },
  { target: "comic", label: "Comic Cast" },
  { target: "model3d", label: "Image to 3D" },
  { target: "gallery", label: "Save to Gallery" },
];

const TEXT_TARGETS: ReadonlyArray<{ target: ExtensionTextTarget; label: string }> = [
  { target: "positive_append", label: "Append to Positive Prompt" },
  { target: "positive_replace", label: "Replace Positive Prompt" },
  { target: "negative_append", label: "Append to Negative Prompt" },
  { target: "negative_replace", label: "Replace Negative Prompt" },
  { target: "preset", label: "Save as Prompt Preset" },
  { target: "wildcard", label: "Save as Wildcard" },
];

const MENU_PARENT_IMAGE = "mooshieui-send-image";
const MENU_PARENT_TEXT = "mooshieui-send-text";
const MENU_TAG_IMAGE = "mooshieui-tag-image";
const MENU_FIND_GALLERY = "mooshieui-find-gallery";
const MENU_REGION_SNIP = "mooshieui-region-snip";

const inspectCache = new Map<string, ImageInspectResult>();
const inFlightInspect = new Map<string, Promise<ImageInspectResult | null>>();

let activeQueuePollTimer: ReturnType<typeof setTimeout> | null = null;

function rememberInspectResult(url: string, result: ImageInspectResult): void {
  if (inspectCache.has(url)) inspectCache.delete(url);
  inspectCache.set(url, result);
  while (inspectCache.size > MAX_INSPECT_CACHE) {
    const oldest = inspectCache.keys().next().value;
    if (!oldest) break;
    inspectCache.delete(oldest);
  }
}

function mimeForBytes(bytes: Uint8Array): string | null {
  const fmt = detectFormat(bytes);
  switch (fmt) {
    case "png":
      return "image/png";
    case "jpeg":
      return "image/jpeg";
    case "webp":
      return "image/webp";
    case "gif":
      return "image/gif";
    case "jxl":
      return "image/jxl";
    case "avif":
      return "image/avif";
    default:
      if (bytes.length >= 2 && bytes[0] === 0x42 && bytes[1] === 0x4d) {
        return "image/bmp";
      }
      return null;
  }
}

async function fetchImageBytes(
  rawUrl: string,
): Promise<{ bytes: Uint8Array; mimeType: string; filename: string }> {
  if (rawUrl.startsWith("data:")) {
    const bytes = base64ToBytes(rawUrl);
    const mime = mimeForBytes(bytes);
    if (!mime) throw new Error("Unsupported image data URI");
    return { bytes, mimeType: mime, filename: "extension_image.png" };
  }

  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    throw new Error("Invalid image URL");
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error("Only http(s) and data image URLs can be fetched");
  }

  let resp: Response;
  try {
    resp = await fetch(parsed.toString(), {
      credentials: "omit",
      cache: "force-cache",
    });
  } catch (err) {
    throw new Error(err instanceof Error ? err.message : "Network fetch failed");
  }

  if (!resp.ok) {
    resp = await fetch(parsed.toString(), {
      credentials: "include",
      cache: "force-cache",
    });
  }
  if (!resp.ok) {
    throw new Error(`Image fetch returned HTTP ${resp.status}`);
  }

  const contentLength = Number(resp.headers.get("content-length") ?? 0);
  if (contentLength > MAX_FETCH_BYTES) {
    throw new Error("Image exceeds 25 MB limit");
  }

  const buf = await resp.arrayBuffer();
  if (buf.byteLength === 0 || buf.byteLength > MAX_FETCH_BYTES) {
    throw new Error("Empty or oversized image payload");
  }

  const bytes = new Uint8Array(buf);
  const mimeType = mimeForBytes(bytes);
  if (!mimeType) {
    throw new Error("Fetched file is not a supported image");
  }

  return {
    bytes,
    mimeType,
    filename: inferFilenameFromUrl(rawUrl, "extension_import.png"),
  };
}

async function inspectImageUrl(url: string): Promise<ImageInspectResult | null> {
  const cached = inspectCache.get(url);
  if (cached) return cached;

  const existing = inFlightInspect.get(url);
  if (existing) return existing;

  const task = (async (): Promise<ImageInspectResult | null> => {
    try {
      const { bytes } = await fetchImageBytes(url);
      const report = await verifyBytes(bytes);
      const summary = summarizeReport(url, report);
      rememberInspectResult(url, summary);
      return summary;
    } catch {
      return null;
    } finally {
      inFlightInspect.delete(url);
    }
  })();

  inFlightInspect.set(url, task);
  return task;
}

async function notifyTab(tabId: number | undefined, msg: ContentMessage): Promise<void> {
  if (tabId == null) return;
  try {
    await ext.tabs.sendMessage(tabId, msg);
  } catch {
    // Ignore tabs without content script (e.g. chrome:// or about: pages).
  }
}

async function notifyActiveTab(msg: ContentMessage): Promise<void> {
  const tabs = await ext.tabs.queryActive();
  const active = tabs[0];
  await notifyTab(active?.id, msg);
}

async function sendImageUrlToMooshieUi(
  url: string,
  target: ExtensionImageTarget,
  tab?: WebExtTab,
  focus?: boolean,
): Promise<{ ok: boolean; error?: string }> {
  const settings = await loadSettings();
  try {
    const { bytes, mimeType, filename } = await fetchImageBytes(url);
    const res = await bridgeClient.importImage(settings, {
      imageBase64: bytesToBase64(bytes),
      filename,
      mimeType,
      target,
      sourceUrl: tab?.url,
      pageTitle: tab?.title,
      focus,
    });
    if (!res.ok) {
      await notifyTab(tab?.id, {
        type: "SHOW_TOAST",
        level: "error",
        title: "MooshieUI import failed",
        detail: res.error,
      });
      return { ok: false, error: res.error };
    }
    await notifyTab(tab?.id, {
      type: "SHOW_TOAST",
      level: "success",
      title: target === "gallery" ? "Saved to MooshieUI Gallery" : "Sent to MooshieUI",
      detail: res.data.gallery_filename ?? target,
    });
    return { ok: true };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    await notifyTab(tab?.id, {
      type: "SHOW_TOAST",
      level: "error",
      title: "Could not read image",
      detail: message,
    });
    return { ok: false, error: message };
  }
}

async function interrogateImageUrlForTab(url: string, tabId?: number): Promise<{ ok: boolean; error?: string }> {
  const settings = await loadSettings();
  try {
    await notifyTab(tabId, {
      type: "SHOW_TOAST",
      level: "info",
      title: "Tagging image with MooshieUI...",
    });
    const { bytes } = await fetchImageBytes(url);
    const res = await bridgeClient.interrogate(settings, bytesToBase64(bytes));
    if (!res.ok) {
      await notifyTab(tabId, {
        type: "SHOW_TOAST",
        level: "error",
        title: "Tagging failed",
        detail: res.error,
      });
      return { ok: false, error: res.error };
    }

    const r = res.data.result ?? {};
    const artistTags = (r.artist_tags ?? []).map((t) => t.name.replace(/_/g, " "));
    const characterTags = (r.character_tags ?? []).map((t) => t.name.replace(/_/g, " "));
    const generalTags = (r.general_tags ?? r.tags ?? []).map((t) => t.name.replace(/_/g, " "));

    await notifyTab(tabId, {
      type: "SHOW_TAG_RESULT",
      imageUrl: url,
      promptString: res.data.prompt_string || r.prompt_string || "",
      artistTags,
      characterTags,
      generalTags,
    });
    return { ok: true };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    await notifyTab(tabId, {
      type: "SHOW_TOAST",
      level: "error",
      title: "Tagging failed",
      detail: message,
    });
    return { ok: false, error: message };
  }
}

async function lookupGalleryForTab(url: string, tabId?: number): Promise<{ ok: boolean; error?: string }> {
  const settings = await loadSettings();
  try {
    const { bytes } = await fetchImageBytes(url);
    const res = await bridgeClient.lookupGallery(settings, bytesToBase64(bytes));
    if (!res.ok) {
      await notifyTab(tabId, {
        type: "SHOW_TOAST",
        level: "error",
        title: "Gallery lookup failed",
        detail: res.error,
      });
      return { ok: false, error: res.error };
    }

    await notifyTab(tabId, {
      type: "SHOW_GALLERY_MATCH",
      found: res.data.found,
      filename: res.data.filename ?? null,
      matchSource: res.data.match_source ?? null,
      watermarkIdHex: res.data.watermark_id_hex ?? null,
    });
    return { ok: true };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    await notifyTab(tabId, {
      type: "SHOW_TOAST",
      level: "error",
      title: "Gallery lookup failed",
      detail: message,
    });
    return { ok: false, error: message };
  }
}

async function beginRegionSnip(tab?: WebExtTab): Promise<{ ok: boolean; error?: string }> {
  const targetTab = tab ?? (await ext.tabs.queryActive())[0];
  if (!targetTab?.id) {
    return { ok: false, error: "No active browser tab found" };
  }
  try {
    const dataUrl = await ext.tabs.captureVisibleTab(targetTab.windowId);
    await ext.tabs.sendMessage(targetTab.id, {
      type: "OPEN_REGION_SNIP",
      screenshotDataUrl: dataUrl,
    } satisfies ContentMessage);
    return { ok: true };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    await notifyTab(targetTab.id, {
      type: "SHOW_TOAST",
      level: "error",
      title: "Screen capture unavailable on this page",
      detail: message,
    });
    return { ok: false, error: message };
  }
}

async function buildContextMenus(): Promise<void> {
  await ext.contextMenus.resetAndBuild((create) => {
    create({
      id: MENU_PARENT_IMAGE,
      title: "Send to MooshieUI",
      contexts: ["image"],
    });
    for (const item of IMAGE_TARGETS) {
      create({
        id: `img:${item.target}`,
        parentId: MENU_PARENT_IMAGE,
        title: item.label,
        contexts: ["image"],
      });
    }

    create({
      id: MENU_TAG_IMAGE,
      title: "Tag This Image (MooshieUI)",
      contexts: ["image"],
    });
    create({
      id: MENU_FIND_GALLERY,
      title: "Find Original in MooshieUI Gallery",
      contexts: ["image"],
    });

    create({
      id: MENU_PARENT_TEXT,
      title: "Send text to MooshieUI",
      contexts: ["selection"],
    });
    for (const item of TEXT_TARGETS) {
      create({
        id: `txt:${item.target}`,
        parentId: MENU_PARENT_TEXT,
        title: item.label,
        contexts: ["selection"],
      });
    }

    create({
      id: MENU_REGION_SNIP,
      title: "Snip Region to MooshieUI",
      contexts: ["page", "image"],
    });
  });
}

async function pollQueueBadge(): Promise<void> {
  if (activeQueuePollTimer) {
    clearTimeout(activeQueuePollTimer);
    activeQueuePollTimer = null;
  }

  const settings = await loadSettings();
  if (!settings.bridgeToken) {
    ext.action.setBadge("");
    ext.action.setTitle("MooshieUI Companion (not paired)");
    return;
  }

  const res = await bridgeClient.getQueue(settings);
  if (!res.ok) {
    ext.action.setBadge("");
    ext.action.setTitle("MooshieUI Companion (offline)");
    return;
  }

  const q = res.data;
  if (!q.generating) {
    ext.action.setBadge("");
    ext.action.setTitle("MooshieUI Companion (connected)");
    return;
  }

  let text = String(Math.max(1, q.queue_total));
  if (q.current_progress && q.current_progress.max_steps > 0) {
    const pct = Math.min(
      99,
      Math.max(1, Math.round((q.current_progress.step / q.current_progress.max_steps) * 100)),
    );
    text = `${pct}%`;
  }
  ext.action.setBadge(text, "#6366f1");
  ext.action.setTitle(`MooshieUI generating (${q.queue_total} queued)`);

  activeQueuePollTimer = setTimeout(() => {
    void pollQueueBadge();
  }, 4000);
}

async function broadcastSettingsToActiveTab(settings: ExtensionSettings): Promise<void> {
  await notifyActiveTab({
    type: "SETTINGS_UPDATED",
    settings,
  });
}

ext.runtime.onInstalled(() => {
  void buildContextMenus();
  ext.alarms.createPeriodic(QUEUE_ALARM_NAME, 1);
  void pollQueueBadge();
});

ext.runtime.onStartup(() => {
  void buildContextMenus();
  ext.alarms.createPeriodic(QUEUE_ALARM_NAME, 1);
  void pollQueueBadge();
});

ext.alarms.onAlarm((alarm) => {
  if (alarm.name === QUEUE_ALARM_NAME) {
    void pollQueueBadge();
  }
});

ext.commands.onCommand((command, tab) => {
  if (command === "region-snip") {
    void beginRegionSnip(tab);
  }
});

ext.contextMenus.onClicked((info: ContextMenuClickInfo, tab?: WebExtTab) => {
  const id = String(info.menuItemId);

  if (id === MENU_REGION_SNIP) {
    void beginRegionSnip(tab);
    return;
  }

  if (id.startsWith("img:")) {
    if (!info.srcUrl) return;
    const target = id.slice(4) as ExtensionImageTarget;
    void sendImageUrlToMooshieUi(info.srcUrl, target, tab);
    return;
  }

  if (id === MENU_TAG_IMAGE) {
    if (!info.srcUrl) return;
    void interrogateImageUrlForTab(info.srcUrl, tab?.id);
    return;
  }

  if (id === MENU_FIND_GALLERY) {
    if (!info.srcUrl) return;
    void lookupGalleryForTab(info.srcUrl, tab?.id);
    return;
  }

  if (id.startsWith("txt:")) {
    const selection = info.selectionText?.trim();
    if (!selection) return;
    const target = id.slice(4) as ExtensionTextTarget;
    void (async () => {
      const settings = await loadSettings();
      const res = await bridgeClient.importText(settings, {
        text: selection,
        target,
        sourceUrl: tab?.url,
        name: target === "preset" || target === "wildcard" ? (tab?.title?.slice(0, 48) || undefined) : undefined,
      });
      await notifyTab(tab?.id, {
        type: "SHOW_TOAST",
        level: res.ok ? "success" : "error",
        title: res.ok ? "Sent text to MooshieUI" : "Text import failed",
        detail: res.ok ? target : res.error,
      });
    })();
  }
});

ext.runtime.onMessage(async (rawMsg, sender) => {
  const msg = rawMsg as BgMessage;
  if (!msg || typeof msg.type !== "string") {
    return { ok: false, error: "Invalid extension message" };
  }

  switch (msg.type) {
    case "GET_SETTINGS": {
      return { ok: true, settings: await loadSettings() };
    }

    case "SAVE_SETTINGS": {
      const next = await saveSettings(msg.settings);
      await broadcastSettingsToActiveTab(next);
      void pollQueueBadge();
      return { ok: true, settings: next };
    }

    case "TEST_CONNECTION": {
      const settings = await loadSettings();
      const res = await bridgeClient.getStatus(settings);
      void pollQueueBadge();
      return res;
    }

    case "INSPECT_IMAGE_URL": {
      const result = await inspectImageUrl(msg.url);
      return { ok: true, result };
    }

    case "SEND_IMAGE_URL": {
      return sendImageUrlToMooshieUi(
        msg.url,
        msg.target,
        sender.tab ?? { title: msg.pageTitle },
        msg.focus,
      );
    }

    case "SEND_IMAGE_BASE64": {
      const settings = await loadSettings();
      const res = await bridgeClient.importImage(settings, {
        imageBase64: msg.imageBase64,
        filename: msg.filename,
        mimeType: msg.mimeType,
        target: msg.target,
        sourceUrl: msg.sourceUrl ?? sender.tab?.url,
        pageTitle: msg.pageTitle ?? sender.tab?.title,
        focus: msg.focus,
      });
      return res.ok ? { ok: true, data: res.data } : { ok: false, error: res.error };
    }

    case "SEND_TEXT": {
      const settings = await loadSettings();
      const res = await bridgeClient.importText(settings, {
        text: msg.text,
        target: msg.target,
        negative: msg.negative,
        name: msg.name,
        tags: msg.tags,
        sourceUrl: msg.sourceUrl ?? sender.tab?.url,
        focus: msg.focus,
      });
      return res.ok ? { ok: true, data: res.data } : { ok: false, error: res.error };
    }

    case "INTERROGATE_URL": {
      return interrogateImageUrlForTab(msg.url, sender.tab?.id);
    }

    case "INTERROGATE_BASE64": {
      const settings = await loadSettings();
      const res = await bridgeClient.interrogate(settings, msg.imageBase64);
      if (!res.ok) return { ok: false, error: res.error };
      const r = res.data.result ?? {};
      await notifyTab(sender.tab?.id, {
        type: "SHOW_TAG_RESULT",
        imageUrl: "",
        promptString: res.data.prompt_string || r.prompt_string || "",
        artistTags: (r.artist_tags ?? []).map((t) => t.name.replace(/_/g, " ")),
        characterTags: (r.character_tags ?? []).map((t) => t.name.replace(/_/g, " ")),
        generalTags: (r.general_tags ?? r.tags ?? []).map((t) => t.name.replace(/_/g, " ")),
      });
      return { ok: true, data: res.data };
    }

    case "CHECK_MODELS": {
      const settings = await loadSettings();
      if (!settings.bridgeToken) return { ok: false, error: "not_paired" };
      return bridgeClient.checkModels(settings, {
        hashes: msg.hashes,
        filenames: msg.filenames,
        civitaiModelId: msg.civitaiModelId,
        civitaiVersionId: msg.civitaiVersionId,
      });
    }

    case "DOWNLOAD_MODEL": {
      const settings = await loadSettings();
      const res = await bridgeClient.downloadModel(settings, {
        source: msg.source,
        civitaiModelId: msg.civitaiModelId,
        civitaiVersionId: msg.civitaiVersionId,
        hfRepo: msg.hfRepo,
        hfPath: msg.hfPath,
        category: msg.category,
        filename: msg.filename,
        url: msg.url,
      });
      if (res.ok) {
        ext.notifications.notify(
          "MooshieUI Model Download",
          `${res.data.filename} (${res.data.status}) -> ${res.data.category}`,
        );
      }
      return res;
    }

    case "GET_DOWNLOADS": {
      const settings = await loadSettings();
      return bridgeClient.getDownloads(settings);
    }

    case "GET_QUEUE": {
      const settings = await loadSettings();
      const res = await bridgeClient.getQueue(settings);
      if (res.ok && res.data.generating) {
        void pollQueueBadge();
      } else {
        ext.action.setBadge("");
      }
      return res;
    }

    case "CANCEL_QUEUE": {
      const settings = await loadSettings();
      const res = await bridgeClient.cancelQueue(settings, {
        promptId: msg.promptId,
        all: msg.all,
      });
      void pollQueueBadge();
      return res;
    }

    case "GET_RECENT_GALLERY": {
      const settings = await loadSettings();
      return bridgeClient.getRecentGallery(settings, msg.limit ?? 12);
    }

    case "FETCH_BRIDGE_IMAGE": {
      const settings = await loadSettings();
      return bridgeClient.fetchBinaryAsDataUrl(settings, msg.path);
    }

    case "LOOKUP_GALLERY_URL": {
      return lookupGalleryForTab(msg.url, sender.tab?.id);
    }

    case "REVEAL_GALLERY": {
      const settings = await loadSettings();
      return bridgeClient.revealGallery(settings, msg.filename);
    }

    case "START_REGION_SNIP": {
      return beginRegionSnip();
    }
  }
});
