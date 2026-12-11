import { base64ToBytes } from "../shared/bytes.ts";
import { parsePairingInput } from "../shared/storage.ts";
import type {
  BgMessage,
  BridgeDownloadStatus,
  BridgeGalleryRecentItem,
  BridgeJobStatus,
  BridgeOutcome,
  BridgeQueueResponse,
  BridgeSetupEntry,
  BridgeStatusResponse,
  ExtensionSettings,
} from "../shared/types.ts";
import { ext } from "../shared/webext.ts";

let currentSettings: ExtensionSettings | null = null;
let currentHost: string | null = null;
let queueTimer: ReturnType<typeof setInterval> | null = null;
let jobPollTimer: ReturnType<typeof setTimeout> | null = null;
let lastPreviewPromptId: string | null = null;
let cachedSetups: BridgeSetupEntry[] = [];
let setupsLoaded = false;

function byId<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`Missing popup element #${id}`);
  return node as T;
}

function sendBg<T>(msg: BgMessage): Promise<T> {
  return ext.runtime.sendMessage<T>(msg);
}

function setConnectionStatus(
  state: "online" | "offline" | "unpaired",
  text: string,
): void {
  const badge = byId<HTMLDivElement>("conn-badge");
  badge.className = `conn ${state}`;
  badge.textContent = text;
}

function setupTabs(): void {
  const tabButtons = Array.from(document.querySelectorAll<HTMLButtonElement>(".tab"));
  const panels: Record<string, HTMLElement> = {
    queue: byId("panel-queue"),
    generate: byId("panel-generate"),
    gallery: byId("panel-gallery"),
    settings: byId("panel-settings"),
  };

  for (const btn of tabButtons) {
    btn.onclick = () => {
      const target = btn.dataset.tab || "queue";
      tabButtons.forEach((b) => b.classList.toggle("active", b === btn));
      Object.entries(panels).forEach(([k, panel]) => {
        panel.classList.toggle("active", k === target);
      });
      if (target === "generate" && !setupsLoaded) void refreshSetups();
      if (target === "gallery") void refreshGallery();
      if (target === "queue") void refreshQueue();
    };
  }
}

async function initActiveSiteToggle(): Promise<void> {
  const tabs = await ext.tabs.queryActive();
  const rawUrl = tabs[0]?.url;
  if (!rawUrl) return;
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return;
    currentHost = parsed.hostname.toLowerCase();
  } catch {
    return;
  }

  const card = byId<HTMLDivElement>("site-toggle-card");
  const label = byId<HTMLSpanElement>("site-host-label");
  const toggle = byId<HTMLInputElement>("site-badges-toggle");
  card.classList.remove("hidden");
  label.textContent = currentHost;
  toggle.checked = !!currentSettings && !currentSettings.disabledHosts.includes(currentHost);

  toggle.onchange = async () => {
    if (!currentSettings || !currentHost) return;
    const hosts = new Set(currentSettings.disabledHosts);
    if (toggle.checked) hosts.delete(currentHost);
    else hosts.add(currentHost);
    const resp = await sendBg<{ ok: boolean; settings: ExtensionSettings }>({
      type: "SAVE_SETTINGS",
      settings: { disabledHosts: Array.from(hosts) },
    });
    if (resp?.settings) currentSettings = resp.settings;
  };
}

async function refreshConnection(): Promise<void> {
  if (!currentSettings?.bridgeToken) {
    setConnectionStatus("unpaired", "Not paired");
    return;
  }
  const res = await sendBg<BridgeOutcome<BridgeStatusResponse>>({ type: "TEST_CONNECTION" });
  if (res.ok) {
    setConnectionStatus("online", `Connected v${res.data.version}`);
  } else if (res.code === "unauthorized") {
    setConnectionStatus("unpaired", "Invalid token");
  } else {
    setConnectionStatus("offline", "Offline");
  }
}

async function refreshQueue(): Promise<void> {
  const summaryEl = byId<HTMLDivElement>("queue-summary");
  const trackEl = byId<HTMLDivElement>("progress-track");
  const fillEl = byId<HTMLDivElement>("progress-fill");
  const cancelBtn = byId<HTMLButtonElement>("cancel-queue-btn");
  const previewImg = byId<HTMLImageElement>("queue-preview");

  if (!currentSettings?.bridgeToken) {
    summaryEl.textContent = "Pair extension in Settings to monitor queue.";
    trackEl.classList.add("hidden");
    cancelBtn.classList.add("hidden");
    previewImg.classList.add("hidden");
    return;
  }

  const res = await sendBg<BridgeOutcome<BridgeQueueResponse>>({ type: "GET_QUEUE" });
  if (!res.ok) {
    summaryEl.textContent = res.error;
    trackEl.classList.add("hidden");
    cancelBtn.classList.add("hidden");
    previewImg.classList.add("hidden");
    return;
  }

  const q = res.data;
  if (!q.generating) {
    summaryEl.textContent = "Queue idle";
    trackEl.classList.add("hidden");
    cancelBtn.classList.add("hidden");
    previewImg.classList.add("hidden");
    lastPreviewPromptId = null;
  } else {
    cancelBtn.classList.remove("hidden");
    if (q.current_progress && q.current_progress.max_steps > 0) {
      const pct = Math.min(
        100,
        Math.round((q.current_progress.step / q.current_progress.max_steps) * 100),
      );
      summaryEl.textContent = `Generating: step ${q.current_progress.step}/${q.current_progress.max_steps} (${pct}%) | ${q.queue_total} queued`;
      trackEl.classList.remove("hidden");
      fillEl.style.width = `${pct}%`;
    } else {
      summaryEl.textContent = `Queued (${q.queue_total})`;
      trackEl.classList.add("hidden");
    }

    if (q.latest_preview_prompt_id) {
      const pid = q.latest_preview_prompt_id;
      const asset = await sendBg<BridgeOutcome<{ dataUrl: string; mimeType: string }>>({
        type: "FETCH_BRIDGE_IMAGE",
        path: `/api/v1/queue/preview/${encodeURIComponent(pid)}`,
      });
      if (asset.ok) {
        previewImg.src = asset.data.dataUrl;
        previewImg.classList.remove("hidden");
        lastPreviewPromptId = pid;
      } else if (lastPreviewPromptId !== pid) {
        previewImg.classList.add("hidden");
      }
    } else {
      previewImg.classList.add("hidden");
    }
  }

  const dlRes = await sendBg<BridgeOutcome<{ ok: boolean; downloads: BridgeDownloadStatus[] }>>({
    type: "GET_DOWNLOADS",
  });
  const dlCard = byId<HTMLDivElement>("downloads-card");
  const dlList = byId<HTMLDivElement>("downloads-list");
  dlList.replaceChildren();
  if (dlRes.ok && dlRes.data.downloads.length > 0) {
    dlCard.classList.remove("hidden");
    for (const item of dlRes.data.downloads.slice(0, 5)) {
      const row = document.createElement("div");
      row.className = "dl-row";
      const name = document.createElement("span");
      name.textContent = item.filename;
      const state = document.createElement("span");
      const pct =
        item.total > 0 ? ` ${Math.round((item.downloaded / item.total) * 100)}%` : "";
      state.textContent = `${item.status}${pct}`;
      row.append(name, state);
      dlList.appendChild(row);
    }
  } else {
    dlCard.classList.add("hidden");
  }
}

async function copyGalleryPng(item: BridgeGalleryRecentItem, btn: HTMLButtonElement): Promise<void> {
  btn.disabled = true;
  const origText = btn.textContent || "Copy PNG";
  btn.textContent = "...";
  try {
    const asset = await sendBg<BridgeOutcome<{ dataUrl: string; mimeType: string }>>({
      type: "FETCH_BRIDGE_IMAGE",
      path: `${item.file_url}?format=png`,
    });
    if (!asset.ok) throw new Error(asset.error);
    const bytes = base64ToBytes(asset.data.dataUrl);
    const blob = new Blob([new Uint8Array(bytes)], { type: "image/png" });
    await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
    btn.textContent = "Copied";
    setTimeout(() => {
      btn.textContent = origText;
      btn.disabled = false;
    }, 1500);
  } catch {
    btn.textContent = "Failed";
    setTimeout(() => {
      btn.textContent = origText;
      btn.disabled = false;
    }, 1500);
  }
}

async function refreshGallery(): Promise<void> {
  const statusEl = byId<HTMLDivElement>("gallery-status");
  const gridEl = byId<HTMLDivElement>("gallery-grid");
  gridEl.replaceChildren();

  if (!currentSettings?.bridgeToken) {
    statusEl.textContent = "Pair extension in Settings to view recent gallery outputs.";
    return;
  }

  statusEl.textContent = "Loading...";
  const res = await sendBg<BridgeOutcome<{ ok: boolean; items: BridgeGalleryRecentItem[] }>>({
    type: "GET_RECENT_GALLERY",
    limit: 12,
  });
  if (!res.ok) {
    statusEl.textContent = res.error;
    return;
  }
  const items = res.data.items.filter((i) => !i.is_video);
  if (items.length === 0) {
    statusEl.textContent = "No gallery images found yet.";
    return;
  }
  statusEl.textContent = "";

  for (const item of items) {
    const tile = document.createElement("div");
    tile.className = "tile";

    const img = document.createElement("img");
    img.alt = item.filename;
    img.loading = "lazy";
    void sendBg<BridgeOutcome<{ dataUrl: string; mimeType: string }>>({
      type: "FETCH_BRIDGE_IMAGE",
      path: item.thumbnail_url,
    }).then((thumb) => {
      if (thumb.ok) img.src = thumb.data.dataUrl;
    });

    const copyBtn = document.createElement("button");
    copyBtn.type = "button";
    copyBtn.className = "tile-btn";
    copyBtn.textContent = "Copy PNG";
    copyBtn.onclick = () => void copyGalleryPng(item, copyBtn);

    const revealBtn = document.createElement("button");
    revealBtn.type = "button";
    revealBtn.className = "tile-btn";
    revealBtn.textContent = "Open";
    revealBtn.onclick = async () => {
      await sendBg({ type: "REVEAL_GALLERY", filename: item.filename });
    };

    const actions = document.createElement("div");
    actions.className = "tile-actions";
    actions.append(copyBtn, revealBtn);

    tile.append(img, actions);
    gridEl.appendChild(tile);
  }
}

function setGenStatus(kind: "ok" | "err" | "", text: string): void {
  const el = byId<HTMLDivElement>("gen-status");
  el.className = `feedback ${kind}`;
  el.textContent = text;
}

function updateSelectedSetupMeta(): void {
  const select = byId<HTMLSelectElement>("gen-model");
  const meta = byId<HTMLDivElement>("gen-setup-meta");
  const match = cachedSetups.find((s) => s.model === select.value);
  if (!match) {
    meta.textContent =
      cachedSetups.length === 0
        ? "Generate at least once in MooshieUI to unlock quick presets."
        : "";
    return;
  }
  const backend = match.is_novelai ? "NovelAI" : "ComfyUI";
  meta.textContent = `${backend} | ${match.mode} | ${match.width}x${match.height}`;
}

async function refreshSetups(): Promise<void> {
  const select = byId<HTMLSelectElement>("gen-model");
  const meta = byId<HTMLDivElement>("gen-setup-meta");
  const btn = byId<HTMLButtonElement>("quick-gen-btn");
  select.replaceChildren();

  if (!currentSettings?.bridgeToken) {
    meta.textContent = "Pair extension in Settings to load model setups.";
    btn.disabled = true;
    return;
  }

  meta.textContent = "Loading saved setups...";
  const res = await sendBg<BridgeOutcome<{ ok: boolean; setups: BridgeSetupEntry[] }>>({
    type: "LIST_SETUPS",
  });
  if (!res.ok) {
    meta.textContent = res.error;
    btn.disabled = true;
    return;
  }

  cachedSetups = res.data.setups;
  setupsLoaded = true;
  if (cachedSetups.length === 0) {
    meta.textContent = "Generate once inside MooshieUI to save a reusable model setup.";
    btn.disabled = true;
    return;
  }

  for (const setup of cachedSetups) {
    const opt = document.createElement("option");
    opt.value = setup.model;
    opt.textContent = setup.model;
    select.appendChild(opt);
  }
  btn.disabled = false;
  updateSelectedSetupMeta();
}

function stopJobPolling(): void {
  if (jobPollTimer) {
    clearTimeout(jobPollTimer);
    jobPollTimer = null;
  }
}

async function copyFilePngByName(filename: string, btn: HTMLButtonElement): Promise<void> {
  const orig = btn.textContent || "Copy PNG";
  btn.disabled = true;
  btn.textContent = "...";
  try {
    const asset = await sendBg<BridgeOutcome<{ dataUrl: string; mimeType: string }>>({
      type: "FETCH_BRIDGE_IMAGE",
      path: `/api/v1/gallery/file/${encodeURIComponent(filename)}?format=png`,
    });
    if (!asset.ok) throw new Error(asset.error);
    const bytes = base64ToBytes(asset.data.dataUrl);
    const blob = new Blob([new Uint8Array(bytes)], { type: "image/png" });
    await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
    btn.textContent = "Copied";
  } catch {
    btn.textContent = "Failed";
  } finally {
    setTimeout(() => {
      btn.textContent = orig;
      btn.disabled = false;
    }, 1500);
  }
}

function renderCompletedJob(job: BridgeJobStatus): void {
  const first = job.images[0];
  if (!first) return;
  const card = byId<HTMLDivElement>("gen-result-card");
  const img = byId<HTMLImageElement>("gen-result-img");
  const copyBtn = byId<HTMLButtonElement>("gen-copy-png-btn");
  const openBtn = byId<HTMLButtonElement>("gen-open-btn");

  card.classList.remove("hidden");
  void sendBg<BridgeOutcome<{ dataUrl: string; mimeType: string }>>({
    type: "FETCH_BRIDGE_IMAGE",
    path: `/api/v1/gallery/thumbnail/${encodeURIComponent(first.filename)}`,
  }).then((res) => {
    if (res.ok) img.src = res.data.dataUrl;
  });

  copyBtn.onclick = () => void copyFilePngByName(first.filename, copyBtn);
  openBtn.onclick = async () => {
    await sendBg({ type: "REVEAL_GALLERY", filename: first.filename });
  };
}

function scheduleJobPoll(jobId: string): void {
  stopJobPolling();
  jobPollTimer = setTimeout(async () => {
    const res = await sendBg<BridgeOutcome<{ ok: boolean; job: BridgeJobStatus }>>({
      type: "GET_JOB_STATUS",
      jobId,
    });
    if (!res.ok) {
      setGenStatus("err", res.error);
      byId<HTMLButtonElement>("quick-gen-btn").disabled = false;
      return;
    }

    const job = res.data.job;
    if (job.status === "queued" || job.status === "running") {
      setGenStatus("", `${job.status === "running" ? "Generating" : "Queued"} (${job.model})...`);
      scheduleJobPoll(jobId);
      return;
    }

    byId<HTMLButtonElement>("quick-gen-btn").disabled = false;
    if (job.status === "done") {
      setGenStatus("ok", `Finished (${job.model}, seed ${job.seed})`);
      renderCompletedJob(job);
      void refreshQueue();
    } else if (job.status === "cancelled") {
      setGenStatus("err", "Generation cancelled.");
    } else {
      setGenStatus("err", job.error || "Generation failed.");
    }
  }, 1200);
}

async function startQuickGenerate(): Promise<void> {
  const prompt = byId<HTMLTextAreaElement>("gen-prompt").value.trim();
  if (!prompt) {
    setGenStatus("err", "Enter a prompt first.");
    return;
  }
  const model = byId<HTMLSelectElement>("gen-model").value || undefined;
  const negativePrompt = byId<HTMLTextAreaElement>("gen-negative").value.trim() || undefined;
  const stepsRaw = byId<HTMLInputElement>("gen-steps").value.trim();
  const cfgRaw = byId<HTMLInputElement>("gen-cfg").value.trim();
  const seedRaw = byId<HTMLInputElement>("gen-seed").value.trim();

  const btn = byId<HTMLButtonElement>("quick-gen-btn");
  btn.disabled = true;
  byId<HTMLDivElement>("gen-result-card").classList.add("hidden");
  setGenStatus("", "Queueing generation...");

  const res = await sendBg<BridgeOutcome<{ ok: boolean; job: BridgeJobStatus }>>({
    type: "QUICK_GENERATE",
    prompt,
    negativePrompt,
    model,
    steps: stepsRaw ? Number(stepsRaw) : undefined,
    cfg: cfgRaw ? Number(cfgRaw) : undefined,
    seed: seedRaw ? Number(seedRaw) : undefined,
  });

  if (!res.ok) {
    setGenStatus("err", res.error);
    btn.disabled = false;
    return;
  }

  const job = res.data.job;
  setGenStatus("", `Queued job (${job.model})...`);
  scheduleJobPoll(job.job_id);
}

function hydrateSettingsForm(s: ExtensionSettings): void {
  byId<HTMLInputElement>("bridge-url").value = s.bridgeUrl;
  byId<HTMLInputElement>("bridge-token").value = s.bridgeToken;
  byId<HTMLInputElement>("opt-badges").checked = s.badgesEnabled;
  byId<HTMLInputElement>("opt-badges-all").checked = s.badgeShowAllAi;
  byId<HTMLInputElement>("opt-civitai").checked = s.civitaiButtonsEnabled;
  byId<HTMLInputElement>("opt-booru").checked = s.booruBarEnabled;
  byId<HTMLInputElement>("opt-drag-dock").checked = s.dragDockEnabled;
  byId<HTMLInputElement>("opt-trustmark-auto").checked = s.trustmarkAutoScan;
}

async function saveFeatureOptions(): Promise<void> {
  const resp = await sendBg<{ ok: boolean; settings: ExtensionSettings }>({
    type: "SAVE_SETTINGS",
    settings: {
      badgesEnabled: byId<HTMLInputElement>("opt-badges").checked,
      badgeShowAllAi: byId<HTMLInputElement>("opt-badges-all").checked,
      civitaiButtonsEnabled: byId<HTMLInputElement>("opt-civitai").checked,
      booruBarEnabled: byId<HTMLInputElement>("opt-booru").checked,
      dragDockEnabled: byId<HTMLInputElement>("opt-drag-dock").checked,
      trustmarkAutoScan: byId<HTMLInputElement>("opt-trustmark-auto").checked,
    },
  });
  if (resp?.settings) currentSettings = resp.settings;
}

function setFeedback(kind: "ok" | "err" | "", message: string): void {
  const el = byId<HTMLDivElement>("conn-feedback");
  el.className = `feedback ${kind}`;
  el.textContent = message;
}

async function saveAndTestConnection(): Promise<void> {
  const bridgeUrl = byId<HTMLInputElement>("bridge-url").value.trim();
  const bridgeToken = byId<HTMLInputElement>("bridge-token").value.trim();
  const resp = await sendBg<{ ok: boolean; settings: ExtensionSettings }>({
    type: "SAVE_SETTINGS",
    settings: { bridgeUrl, bridgeToken },
  });
  if (resp?.settings) {
    currentSettings = resp.settings;
    hydrateSettingsForm(resp.settings);
  }
  const status = await sendBg<BridgeOutcome<BridgeStatusResponse>>({ type: "TEST_CONNECTION" });
  if (status.ok) {
    setConnectionStatus("online", `Connected v${status.data.version}`);
    setFeedback("ok", `Connected to MooshieUI ${status.data.version} (${status.data.mode}).`);
  } else {
    setConnectionStatus(status.code === "unauthorized" ? "unpaired" : "offline", status.code);
    setFeedback("err", status.error);
  }
}

async function init(): Promise<void> {
  setupTabs();

  const resp = await sendBg<{ ok: boolean; settings: ExtensionSettings }>({
    type: "GET_SETTINGS",
  });
  currentSettings = resp.settings;
  hydrateSettingsForm(currentSettings);
  await initActiveSiteToggle();

  byId<HTMLButtonElement>("snip-btn").onclick = async () => {
    await sendBg({ type: "START_REGION_SNIP" });
    window.close();
  };

  byId<HTMLButtonElement>("cancel-queue-btn").onclick = async () => {
    await sendBg({ type: "CANCEL_QUEUE", all: true });
    void refreshQueue();
  };

  byId<HTMLButtonElement>("refresh-gallery-btn").onclick = () => void refreshGallery();
  byId<HTMLButtonElement>("refresh-setups-btn").onclick = () => void refreshSetups();
  byId<HTMLSelectElement>("gen-model").onchange = () => updateSelectedSetupMeta();
  byId<HTMLButtonElement>("quick-gen-btn").onclick = () => void startQuickGenerate();

  byId<HTMLButtonElement>("apply-pairing-btn").onclick = async () => {
    const raw = byId<HTMLTextAreaElement>("pairing-paste").value;
    const parsed = parsePairingInput(raw);
    if (!parsed) {
      setFeedback("err", "Invalid Pairing JSON or token.");
      return;
    }
    if (parsed.url) byId<HTMLInputElement>("bridge-url").value = parsed.url;
    byId<HTMLInputElement>("bridge-token").value = parsed.token;
    await saveAndTestConnection();
  };

  byId<HTMLButtonElement>("save-conn-btn").onclick = () => void saveAndTestConnection();
  byId<HTMLButtonElement>("test-conn-btn").onclick = () => void saveAndTestConnection();

  for (const id of [
    "opt-badges",
    "opt-badges-all",
    "opt-civitai",
    "opt-booru",
    "opt-drag-dock",
    "opt-trustmark-auto",
  ]) {
    byId<HTMLInputElement>(id).onchange = () => void saveFeatureOptions();
  }

  await refreshConnection();
  await refreshQueue();
  queueTimer = setInterval(() => void refreshQueue(), 2500);
  window.addEventListener("unload", () => {
    if (queueTimer) clearInterval(queueTimer);
    stopJobPolling();
  });
}

void init();
