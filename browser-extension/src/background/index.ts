import { classifyMediaUrl } from "../parsers/media.ts";
import { bridgeClient } from "../shared/bridge.ts";
import { base64ToBytes, bytesToBase64, inferFilenameFromUrl } from "../shared/bytes.ts";
import { loadSettings, saveSettings } from "../shared/storage.ts";
import type {
  BgMessage,
  ContentMessage,
  ExtensionImageTarget,
  ExtensionMediaTarget,
  ExtensionSettings,
  ExtensionTextTarget,
  ImageInspectResult,
  TrustMarkInspectSummary,
} from "../shared/types.ts";
import { ext, type ContextMenuClickInfo, type WebExtTab } from "../shared/webext.ts";
import { verifyBytes } from "../verify/index.ts";
import { detectFormat } from "../verify/containers.ts";
import { summarizeReport } from "../verify/summarize.ts";
import { runTrustMarkDecoder } from "./trustmarkRunner.ts";

const MAX_FETCH_BYTES = 25 * 1024 * 1024;
const MAX_MEDIA_BYTES = 32 * 1024 * 1024;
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
  { target: "character", label: "Extract Character" },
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
const MENU_SCAN_TRUSTMARK = "mooshieui-scan-trustmark";
const MENU_MEDIA_AUDIO = "mooshieui-media-audio";
const MENU_MEDIA_VIDEO = "mooshieui-media-video";
const MENU_MEDIA_LINK = "mooshieui-media-link";
const MENU_REGION_SNIP = "mooshieui-region-snip";

const MEDIA_LINK_PATTERNS = [
  "*://*.suno.com/*",
  "*://app.suno.ai/*",
  "*://*.udio.com/*",
  "*://*.youtube.com/*",
  "*://youtu.be/*",
  "*://*.soundcloud.com/*",
  "*://*.bandcamp.com/*",
  "*://*.spotify.com/*",
  "*://*/*.mp3*",
  "*://*/*.wav*",
  "*://*/*.flac*",
  "*://*/*.ogg*",
  "*://*/*.opus*",
  "*://*/*.m4a*",
  "*://*/*.aac*",
  "*://*/*.mp4*",
  "*://*/*.webm*",
  "*://*/*.mov*",
];

interface CachedTrustMarkEntry {
  summary: TrustMarkInspectSummary;
  galleryFilename: string | null;
}

const inspectCache = new Map<string, ImageInspectResult>();
const inFlightInspect = new Map<string, Promise<ImageInspectResult | null>>();
const trustmarkCache = new Map<string, CachedTrustMarkEntry>();
const inFlightTrustMark = new Map<string, Promise<CachedTrustMarkEntry>>();
const inFlightImageSends = new Set<string>();

let activeQueuePollTimer: ReturnType<typeof setTimeout> | null = null;

function rememberTrustMarkResult(url: string, entry: CachedTrustMarkEntry): void {
  if (trustmarkCache.has(url)) trustmarkCache.delete(url);
  trustmarkCache.set(url, entry);
  while (trustmarkCache.size > MAX_INSPECT_CACHE) {
    const oldest = trustmarkCache.keys().next().value;
    if (!oldest) break;
    trustmarkCache.delete(oldest);
  }
}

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
      cache: "default",
    });
  } catch (err) {
    throw new Error(err instanceof Error ? err.message : "Network fetch failed");
  }

  if (!resp.ok) {
    resp = await fetch(parsed.toString(), {
      credentials: "include",
      cache: "default",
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

function applyTrustMarkToInspectResult(
  summary: ImageInspectResult,
  entry: CachedTrustMarkEntry,
): ImageInspectResult {
  const next: ImageInspectResult = {
    ...summary,
    trustmark: entry.summary,
    galleryFilename: entry.galleryFilename,
  };
  if (entry.summary.status === "mooshieui" && !next.isMooshieUi) {
    next.isMooshieUi = true;
    next.isAi = true;
    next.badgeLabel = "MooshieUI (TrustMark)";
  } else if (entry.summary.status === "third_party" && !next.isAi) {
    next.isAi = true;
    next.badgeLabel = "TrustMark AI";
  }
  return next;
}

async function scanAndMatchTrustMark(
  url: string,
  prefetched?: { bytes: Uint8Array; mimeType: string },
): Promise<CachedTrustMarkEntry> {
  const cached = trustmarkCache.get(url);
  if (cached) return cached;

  const existing = inFlightTrustMark.get(url);
  if (existing) return existing;

  const task = (async (): Promise<CachedTrustMarkEntry> => {
    const loaded = prefetched ?? (await fetchImageBytes(url));
    const decoded = await runTrustMarkDecoder(loaded.bytes, loaded.mimeType);
    const summary: TrustMarkInspectSummary = {
      status: decoded.status,
      mooshieIdHex: decoded.mooshieIdHex,
      version: decoded.version,
    };

    let galleryFilename: string | null = null;
    if (summary.status === "mooshieui" && summary.mooshieIdHex) {
      const settings = await loadSettings();
      if (settings.bridgeToken) {
        const lookup = await bridgeClient.lookupGallery(settings, {
          watermarkIdHex: summary.mooshieIdHex,
        });
        if (lookup.ok && lookup.data.found && lookup.data.filename) {
          galleryFilename = lookup.data.filename;
        }
      }
    }

    const entry: CachedTrustMarkEntry = { summary, galleryFilename };
    rememberTrustMarkResult(url, entry);
    const prevInspect = inspectCache.get(url);
    if (prevInspect) {
      rememberInspectResult(url, applyTrustMarkToInspectResult(prevInspect, entry));
    }
    return entry;
  })().finally(() => {
    inFlightTrustMark.delete(url);
  });

  inFlightTrustMark.set(url, task);
  return task;
}

async function inspectImageUrl(url: string): Promise<ImageInspectResult | null> {
  const cached = inspectCache.get(url);
  if (cached) return cached;

  const existing = inFlightInspect.get(url);
  if (existing) return existing;

  const task = (async (): Promise<ImageInspectResult | null> => {
    try {
      const { bytes, mimeType } = await fetchImageBytes(url);
      const report = await verifyBytes(bytes);
      let summary = summarizeReport(url, report);

      const tmCached = trustmarkCache.get(url);
      if (tmCached) {
        summary = applyTrustMarkToInspectResult(summary, tmCached);
      } else if (!summary.isMooshieUi && !summary.stealthFound) {
        const settings = await loadSettings();
        if (settings.trustmarkAutoScan) {
          try {
            const tmEntry = await scanAndMatchTrustMark(url, { bytes, mimeType });
            summary = applyTrustMarkToInspectResult(summary, tmEntry);
          } catch {
            // Leave metadata result intact if TrustMark decoder fails.
          }
        }
      }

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
  const dedupeKey = `${target}:${url}`;
  if (inFlightImageSends.has(dedupeKey)) {
    return { ok: true };
  }
  inFlightImageSends.add(dedupeKey);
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
  } finally {
    inFlightImageSends.delete(dedupeKey);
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

async function scanTrustMarkForTab(
  url: string,
  tabId?: number,
): Promise<{
  ok: boolean;
  result?: TrustMarkInspectSummary;
  galleryFilename?: string | null;
  error?: string;
}> {
  try {
    await notifyTab(tabId, {
      type: "SHOW_TOAST",
      level: "info",
      title: "Scanning invisible TrustMark watermark...",
    });
    const entry = await scanAndMatchTrustMark(url);
    await notifyTab(tabId, {
      type: "SHOW_TRUSTMARK_RESULT",
      imageUrl: url,
      result: entry.summary,
      galleryFilename: entry.galleryFilename,
    });
    return {
      ok: true,
      result: entry.summary,
      galleryFilename: entry.galleryFilename,
    };
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    await notifyTab(tabId, {
      type: "SHOW_TOAST",
      level: "error",
      title: "TrustMark scan failed",
      detail: message,
    });
    return { ok: false, error: message };
  }
}

async function fetchMediaBytesIfPossible(
  rawUrl: string,
  mediaKind: "audio" | "video",
): Promise<{ bytes: Uint8Array; filename: string } | null> {
  let resp: Response;
  try {
    resp = await fetch(rawUrl, { credentials: "omit", cache: "force-cache" });
    if (!resp.ok) {
      resp = await fetch(rawUrl, { credentials: "include", cache: "force-cache" });
    }
    if (!resp.ok) return null;
    const len = Number(resp.headers.get("content-length") ?? 0);
    if (len > MAX_MEDIA_BYTES) return null;
    const buf = await resp.arrayBuffer();
    if (buf.byteLength === 0 || buf.byteLength > MAX_MEDIA_BYTES) return null;

    const fallback = mediaKind === "audio" ? "audio_reference.mp3" : "video_clip.mp4";
    const filename = inferFilenameFromUrl(rawUrl, fallback);
    const hasValidExt =
      mediaKind === "audio"
        ? /\.(mp3|wav|flac|ogg|opus|m4a|aac|wma)$/i.test(filename)
        : /\.(mp4|webm|mov|m4v|mkv|avi)$/i.test(filename);
    return {
      bytes: new Uint8Array(buf),
      filename: hasValidExt ? filename : fallback,
    };
  } catch {
    return null;
  }
}

async function sendMediaUrlToMooshieUi(
  url: string,
  mediaKind: "audio" | "video",
  target: ExtensionMediaTarget,
  tab?: WebExtTab,
  focus?: boolean,
): Promise<{ ok: boolean; error?: string }> {
  const settings = await loadSettings();
  let mediaBase64: string | undefined;
  let filename: string | undefined;

  if (target !== "music_link") {
    const fetched = await fetchMediaBytesIfPossible(url, mediaKind);
    if (fetched) {
      mediaBase64 = bytesToBase64(fetched.bytes);
      filename = fetched.filename;
    }
  }

  const res = await bridgeClient.importMedia(settings, {
    url,
    mediaBase64,
    filename,
    mediaKind,
    target,
    sourceUrl: tab?.url,
    focus,
  });

  await notifyTab(tab?.id, {
    type: "SHOW_TOAST",
    level: res.ok ? "success" : "error",
    title: res.ok ? "Sent media to MooshieUI" : "Media import failed",
    detail: res.ok ? (filename ?? target) : res.error,
  });

  return res.ok ? { ok: true } : { ok: false, error: res.error };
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
      id: MENU_SCAN_TRUSTMARK,
      title: "Scan Invisible Watermark (TrustMark)",
      contexts: ["image"],
    });

    create({
      id: MENU_MEDIA_AUDIO,
      title: "Send Audio to MooshieUI Music Style",
      contexts: ["audio"],
    });
    create({
      id: MENU_MEDIA_VIDEO,
      title: "Send Video to MooshieUI Scene",
      contexts: ["video"],
    });
    create({
      id: MENU_MEDIA_LINK,
      title: "Send Music / Media Link to MooshieUI",
      contexts: ["link"],
      targetUrlPatterns: MEDIA_LINK_PATTERNS,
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

async function resolveContextImageUrl(
  info: ContextMenuClickInfo,
  tab?: WebExtTab,
): Promise<string | null> {
  if (tab?.id != null) {
    try {
      const resp = (await ext.tabs.sendMessage<{ url?: string | null }>(tab.id, {
        type: "GET_LAST_CONTEXT_IMAGE",
      } satisfies ContentMessage)) as { url?: string | null } | undefined;
      if (
        typeof resp?.url === "string" &&
        (resp.url.startsWith("http://") ||
          resp.url.startsWith("https://") ||
          resp.url.startsWith("data:image/"))
      ) {
        return resp.url;
      }
    } catch {
      // Fall back to browser-reported srcUrl if content script didn't respond.
    }
  }
  return info.srcUrl ?? null;
}

ext.contextMenus.onClicked((info: ContextMenuClickInfo, tab?: WebExtTab) => {
  const id = String(info.menuItemId);

  if (id === MENU_REGION_SNIP) {
    void beginRegionSnip(tab);
    return;
  }

  if (id.startsWith("img:")) {
    const target = id.slice(4) as ExtensionImageTarget;
    void resolveContextImageUrl(info, tab).then((url) => {
      if (url) void sendImageUrlToMooshieUi(url, target, tab);
    });
    return;
  }

  if (id === MENU_TAG_IMAGE) {
    void resolveContextImageUrl(info, tab).then((url) => {
      if (url) void interrogateImageUrlForTab(url, tab?.id);
    });
    return;
  }

  if (id === MENU_FIND_GALLERY) {
    void resolveContextImageUrl(info, tab).then((url) => {
      if (url) void lookupGalleryForTab(url, tab?.id);
    });
    return;
  }

  if (id === MENU_SCAN_TRUSTMARK) {
    void resolveContextImageUrl(info, tab).then((url) => {
      if (url) void scanTrustMarkForTab(url, tab?.id);
    });
    return;
  }

  if (id === MENU_MEDIA_AUDIO && info.srcUrl) {
    const classified = classifyMediaUrl(info.srcUrl, "audio");
    void sendMediaUrlToMooshieUi(
      info.srcUrl,
      "audio",
      classified?.defaultTarget ?? "music_style",
      tab,
    );
    return;
  }

  if (id === MENU_MEDIA_VIDEO && info.srcUrl) {
    void sendMediaUrlToMooshieUi(info.srcUrl, "video", "video_scene", tab);
    return;
  }

  if (id === MENU_MEDIA_LINK) {
    const candidate = info.linkUrl || info.srcUrl;
    if (!candidate) return;
    const classified = classifyMediaUrl(candidate, info.mediaType);
    if (!classified) return;
    void sendMediaUrlToMooshieUi(
      candidate,
      classified.mediaKind,
      classified.defaultTarget,
      tab,
    );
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

async function handleBgMessage(
  rawMsg: unknown,
  sender: { tab?: WebExtTab },
): Promise<unknown> {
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

    case "SCAN_TRUSTMARK_URL": {
      try {
        const entry = await scanAndMatchTrustMark(msg.url);
        return {
          ok: true,
          result: entry.summary,
          galleryFilename: entry.galleryFilename,
        };
      } catch (err) {
        return {
          ok: false,
          error: err instanceof Error ? err.message : String(err),
        };
      }
    }

    case "LIST_SETUPS": {
      const settings = await loadSettings();
      return bridgeClient.listSetups(settings);
    }

    case "QUICK_GENERATE": {
      const settings = await loadSettings();
      const res = await bridgeClient.generate(settings, {
        prompt: msg.prompt,
        negativePrompt: msg.negativePrompt,
        model: msg.model,
        width: msg.width,
        height: msg.height,
        steps: msg.steps,
        cfg: msg.cfg,
        seed: msg.seed,
      });
      if (res.ok) {
        void pollQueueBadge();
      }
      return res;
    }

    case "GET_JOB_STATUS": {
      const settings = await loadSettings();
      return bridgeClient.getJob(settings, msg.jobId);
    }

    case "SEND_MEDIA": {
      return sendMediaUrlToMooshieUi(
        msg.url,
        msg.mediaKind,
        msg.target,
        sender.tab,
        msg.focus,
      );
    }
  }
}

ext.runtime.onMessage((rawMsg, sender) => {
  if (
    rawMsg &&
    typeof rawMsg === "object" &&
    "type" in rawMsg &&
    (rawMsg as { type?: string }).type === "OFFSCREEN_SCAN_TRUSTMARK"
  ) {
    return undefined;
  }
  return handleBgMessage(rawMsg, sender);
});
