<script lang="ts">
  import { untrack } from "svelte";
  import { portal } from "../../utils/portal.js";
  import type { AppConfig, GpuWorkerConfig, InterrogatorModelStatus, LlmProviderState, QueueInfo, RemoteWorkerProbeResult } from "../../types/index.js";
  import { getConfig, updateConfig, stopComfyui, startComfyui, fetchReleaseNotes, importImageDirectory, exportLogs, exportLogsContent, getGalleryPath, setGalleryPath, setStorageLimit, lanRequest, installAttentionBackend, checkAttentionBackend, clearAllQueues, getQueue, getGpuStats, testRemoteWorker, setColabIdleTimeout, stopColabWorker, getComfyuiSnapshots, rollbackComfyui, listInterrogatorModels, deleteInterrogatorModel, addCustomInterrogatorModel, removeCustomInterrogatorModel, eagleStatus, setHfToken } from "../../utils/api.js";
  import type { ReleaseNote, ImportResult, AttentionBackendStatus, BackendSupport, ComfyUiSnapshotSummary } from "../../utils/api.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { autocomplete } from "../../stores/autocomplete.svelte.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { accessibility } from "../../stores/accessibility.svelte.js";
  import { locale, LOCALE_OPTIONS } from "../../stores/locale.svelte.js";
  import { comfyuiUpdate } from "../../stores/comfyuiUpdate.svelte.js";
  import { whatsNew } from "../../stores/whatsNew.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { model3d } from "../../stores/model3d.svelte.js";
  import { DEFAULT_NSFW_KEYWORDS, parseNsfwKeywords } from "../../utils/galleryNsfw.js";
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import OpenModelFolders from "./OpenModelFolders.svelte";
  import ModelManagerModal from "./ModelManagerModal.svelte";
  import BackupRestoreModal from "./BackupRestoreModal.svelte";
  import ColabConnectModal from "./ColabConnectModal.svelte";
  import GpuStatusPanel from "./GpuStatusPanel.svelte";
  import ModelRequestsPanel from "./ModelRequestsPanel.svelte";
  import QualityTagsEditor from "./QualityTagsEditor.svelte";
  import LlmProviderPanel from "./LlmProviderPanel.svelte";
  import { resolveLlmModelTier } from "../../utils/llmTier.js";
  import McpServerPanel from "./McpServerPanel.svelte";
  import ExtensionBridgePanel from "./ExtensionBridgePanel.svelte";
  import CloudProvidersPanel from "./CloudProvidersPanel.svelte";
  import KeyEnvToggle from "./KeyEnvToggle.svelte";
  import NovelAiSavedKeys from "./NovelAiSavedKeys.svelte";
  import InfoTip from "../ui/InfoTip.svelte";
  import { keyEnv, isEnvRef, toStoredKey } from "../../stores/keyEnv.svelte.js";
  import { ipcInvoke, ipcListen, isTauri, isBrowserMode, authHeaders, clearAuthToken, responseErrorText } from "../../utils/ipc.js";
  import { checkForAppUpdate, isUpdateServerUnreachable, packageManagerUpdateCommand, RELEASES_PAGE_URL, type AutoUpdateMode } from "../../utils/updater.js";
  import { updaterPrefs } from "../../stores/updaterPrefs.svelte.js";
  import { requestOsNotificationPermission } from "../../utils/osNotify.js";
  import { playFinishChime } from "../../utils/finishChime.js";
  import { useMobileLayout, isMobileUA, setForceDesktopOverride } from "../../utils/device.js";
  import {
    applyTheme,
    THEME_PALETTES,
    THEME_TONE_FIELDS,
    DEFAULT_THEME_TONE_DARK,
    DEFAULT_THEME_TONE_LIGHT,
  } from "../../utils/theme.js";
  import type { ThemeProfile, ThemeTone } from "../../utils/theme.js";
  import { onMount, onDestroy } from "svelte";
  import { marked } from "marked";
  import DOMPurify from "dompurify";
  import { clearArtistImageCache, getArtistImageCacheCount } from "../../artist-gallery/imageCache.js";
  import { appVersion as getAppVersion } from "../../utils/platformInfo.js";
  import { shortcuts } from "../../stores/shortcuts.svelte.js";
  import {
    DEFAULT_SHORTCUTS,
    SHORTCUT_SCOPES,
    detectConflict,
    formatCombo,
    normalizeCombo,
    splitComboParts,
    type ShortcutConflict,
    type ShortcutScope,
  } from "../../utils/shortcuts.js";
  import type { DownloadEvent } from "@tauri-apps/plugin-updater";

  interface Props {
    userRole?: string;
    mobileFriendly?: boolean;
    requestedCategory?: { key: string; seq: number } | null;
  }

  let { userRole = "admin", mobileFriendly = false, requestedCategory = null }: Props = $props();

  // Layout override: only meaningful on a mobile-capable device in browser mode,
  // where the mobile shell exists. The control lets the user flip between the
  // touch layout and the full desktop interface (resolved at module load).
  const deviceSupportsMobileLayout = isBrowserMode && isMobileUA();
  function switchLayout() {
    // Currently mobile -> force desktop; currently desktop -> clear the override.
    setForceDesktopOverride(useMobileLayout);
    location.reload();
  }

  // Reopen the first-run setup wizard. check_setup auto-recovers the completion
  // marker (main.py present), so we can't clear backend state to force it;
  // instead a one-shot flag survives the reload and App.svelte shows the wizard.
  // Reloading also avoids re-running initApp() in the live session.
  let showRerunSetupConfirm = $state(false);
  let showBackupRestoreModal = $state(false);
  function rerunSetup() {
    localStorage.setItem("mooshieui_force_setup", "1");
    location.reload();
  }

  let settingsScrollEl = $state<HTMLDivElement | null>(null);
  let showScrollToTop = $state(false);

  function onSettingsScroll() {
    showScrollToTop = (settingsScrollEl?.scrollTop ?? 0) > 240;
  }

  function scrollSettingsToTop() {
    settingsScrollEl?.scrollTo({ top: 0, behavior: "smooth" });
  }
  const isAdmin = $derived(userRole === "admin");
  const canManageServer = $derived(userRole === "admin" || userRole === "moderator");

  const activeThemeProfile = $derived.by(() => {
    if (!config?.theme_profile_id) return null;
    const profiles = config.theme_profiles ?? [];
    return profiles.find((profile) => profile.id === config!.theme_profile_id) ?? null;
  });

  /** Open a directory picker. Returns path string or null. */
  async function openDirectoryDialog(title: string): Promise<string | null> {
    if (!isTauri) return null;
    const { open } = await import("@tauri-apps/plugin-dialog");
    const selected = await open({ directory: true, multiple: false, title });
    return typeof selected === "string" ? selected : null;
  }

  // Configure marked for safe rendering (no raw HTML passthrough)
  marked.setOptions({ breaks: true, gfm: true });

  const appVersion = getAppVersion();

  let config = $state<AppConfig | null>(null);
  let eagleCheck = $state<{ ok: boolean; text: string } | null>(null);
  let eagleChecking = $state(false);

  async function testEagle() {
    eagleChecking = true;
    try {
      const version = await eagleStatus();
      eagleCheck = { ok: true, text: locale.t("settings.connection.eagle_ok", { version: version || "?" }) };
    } catch {
      eagleCheck = { ok: false, text: locale.t("settings.connection.eagle_unreachable") };
    } finally {
      eagleChecking = false;
    }
  }
  async function syncPromptAssistantConfig() {
    try {
      const fresh = await getConfig({ force: true });
      if (config) {
        config.prompt_assistant_model_id = fresh.prompt_assistant_model_id;
        config.prompt_assistant_setup_done = fresh.prompt_assistant_setup_done;
      }
    } catch {
      // Non-fatal; Rust already preserves these fields across autosaves.
    }
  }
  let loading = $state(true);
  let saving = $state(false);
  let saved = $state(false);
  let error = $state<string | null>(null);
  let restartNeeded = $state(false);
  let restarting = $state(false);
  let search = $state("");

  let tagUrlInput = $state("");
  let tagFileLoading = $state(false);
  let showQualityTagsWarning = $state(false);
  let showAdvancedModeWarning = $state(false);

  // Attention backend state
  let attentionInstalling = $state(false);
  let attentionError = $state<string | null>(null);
  let attentionStatus = $state<AttentionBackendStatus | null>(null);
  let attentionStatusLoading = $state(false);
  let attentionStatusError = $state<string | null>(null);
  let attentionStatusVenvPath = $state<string | null>(null);
  // ComfyUI version / in-app updater state (desktop only)
  const comfyuiVersion = $derived(comfyuiUpdate.info);
  let comfyuiRollingBack = $state(false);
  let comfyuiRollbackError = $state<string | null>(null);
  let comfyuiRollbackProgress = $state<string | null>(null);
  const comfyuiUpdateBusy = $derived(comfyuiRollingBack || comfyuiUpdate.updating);
  const activeComfyuiProgress = $derived(
    comfyuiRollingBack ? comfyuiRollbackProgress : comfyuiUpdate.progress,
  );
  const activeComfyuiDetail = $derived(comfyuiRollingBack ? null : comfyuiUpdate.detail);
  const activeComfyuiError = $derived(
    comfyuiRollingBack ? comfyuiRollbackError : (comfyuiRollbackError || comfyuiUpdate.error),
  );
  let comfyuiSnapshots = $state<ComfyUiSnapshotSummary[]>([]);
  let confirmRollbackId = $state<string | null>(null);
  let workersDetecting = $state(false);
  let newThemeName = $state("");
  let themeImportError = $state<string | null>(null);
  let themeImportDone = $state(false);
  let themeExportDone = $state(false);
  let themeExportError = $state<string | null>(null);
  let showThemeCreatorModal = $state(false);
  let draftEditingProfileId = $state<string | null>(null);
  let settingsLoadError = $state<string | null>(null);
  let draftThemeName = $state("");
  let draftThemeDark = $state<ThemeTone>({ ...DEFAULT_THEME_TONE_DARK });
  let draftThemeLight = $state<ThemeTone>({ ...DEFAULT_THEME_TONE_LIGHT });
  let draftThemeBackgroundImage = $state<string | null>(null);
  let draftThemeBackgroundFade = $state(0.65);
  let draftThemeHideBranding = $state(false);
  let draftThemeLogoImage = $state<string | null>(null);
  let draftToneLinked = $state<Record<keyof ThemeTone, boolean>>({
    main: true,
    sub: true,
    trim: true,
    background: true,
    text: true,
  });
  let showLogoCropModal = $state(false);
  let pendingLogoDataUrl = $state<string | null>(null);
  let logoCropZoom = $state(1);
  let logoCropPanX = $state(0);
  let logoCropPanY = $state(0);
  let logoCropTarget = $state<"draft" | "active">("draft");

  // OS notification permission state
  let osNotifPermissionDenied = $state(false);

  async function handleOsNotificationsToggle(enabled: boolean) {
    generation.osNotificationsEnabled = enabled;
    generation.saveSettings();
    if (!enabled) {
      osNotifPermissionDenied = false;
      return;
    }
    const perm = await requestOsNotificationPermission();
    if (perm === "denied") {
      osNotifPermissionDenied = true;
      generation.osNotificationsEnabled = false;
      generation.saveSettings();
    } else {
      osNotifPermissionDenied = false;
    }
  }

  // Gallery import state
  let importBusy = $state(false);
  let importResult = $state<ImportResult | null>(null);
  let importError = $state<string | null>(null);
  let linkedFoldersBusy = $state(false);
  // The NSFW keyword box is edited as text and parsed when it loses focus.
  let nsfwKeywordsText = $state(gallery.nsfwKeywords.join(", "));

  // Log export state
  let exportingLogs = $state(false);
  let logExportDone = $state(false);
  let logExportError = $state<string | null>(null);

  // Clear queue state (mod/admin only)
  let clearQueueBusy = $state(false);
  let clearQueueDone = $state(false);
  let clearQueueError = $state<string | null>(null);
  let showClearQueueConfirm = $state(false);

  let remoteWorkerTestStates = $state<
    Record<number, { testing: boolean; result: RemoteWorkerProbeResult | null }>
  >({});
  let colabConnectOpen = $state(false);
  let colabStopConfirmIdx = $state<number | null>(null);
  let colabBusyIdx = $state<number | null>(null);
  let colabActionError = $state<Record<number, string>>({});

  function isValidRemoteWorkerUrl(raw: string | null | undefined): boolean {
    const trimmed = (raw ?? "").trim();
    if (!trimmed) return false;
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
      if (!parsed.hostname || parsed.username || parsed.password || parsed.search || parsed.hash) {
        return false;
      }
      return true;
    } catch {
      return false;
    }
  }

  function ensureGpuWorkers() {
    if (!config) return;
    if (!Array.isArray(config.gpu_workers)) config.gpu_workers = [];
  }

  async function saveGpuWorkersConfig() {
    await autoSave();
    void models.refreshWorkers();
  }

  function addGpuWorker() {
    if (!config) return;
    ensureGpuWorkers();
    config.gpu_workers = [
      ...config.gpu_workers,
      {
        gpu_index: config.gpu_workers.filter((w) => typeof w.remote_url !== "string").length,
        port: null,
        enabled: true,
        label: null,
        vram_mode: null,
        remote_url: null,
        on_demand: false,
      },
    ];
    void saveGpuWorkersConfig();
  }

  function addRemoteGpuWorker() {
    if (!config) return;
    ensureGpuWorkers();
    const next = [...config.gpu_workers];
    if (next.length === 0 && config.server_mode === "autolaunch") {
      next.push({
        gpu_index: 0,
        port: config.server_port,
        enabled: true,
        label: locale.t("settings.gpu.local_default_label"),
        vram_mode: null,
        remote_url: null,
        on_demand: false,
      });
    }
    next.push({
      gpu_index: 0,
      port: null,
      enabled: true,
      label: locale.t("settings.gpu.remote_default_label"),
      vram_mode: null,
      remote_url: "http://127.0.0.1:18188",
      on_demand: true,
    });
    config.gpu_workers = next;
    void saveGpuWorkersConfig();
  }

  function removeGpuWorker(index: number) {
    if (!config) return;
    ensureGpuWorkers();
    remoteWorkerTestStates = {};
    config.gpu_workers = config.gpu_workers.filter((_, i) => i !== index);
    void saveGpuWorkersConfig();
  }

  async function autoDetectGpuWorkers() {
    if (!config) return;
    workersDetecting = true;
    try {
      const existingRemotes = (config.gpu_workers ?? []).filter(
        (w) => typeof w.remote_url === "string",
      );
      const stats = await getGpuStats();
      const detectedLocals = stats
        .filter((gpu) => !gpu.worker?.is_remote)
        .map((gpu) => ({
          gpu_index: gpu.index,
          port: gpu.worker?.port ?? config!.server_port + gpu.index,
          enabled: true,
          label: gpu.name,
          vram_mode: null,
          remote_url: null,
          on_demand: false,
        }));
      if (detectedLocals.length > 0 || existingRemotes.length > 0) {
        config.gpu_workers = [...detectedLocals, ...existingRemotes];
        await saveGpuWorkersConfig();
      }
    } finally {
      workersDetecting = false;
    }
  }

  async function handleColabConnected(workerCfg: GpuWorkerConfig) {
    if (!config) return;
    ensureGpuWorkers();
    const next = [...config.gpu_workers];
    if (next.length === 0 && config.server_mode === "autolaunch") {
      next.push({
        gpu_index: 0,
        port: config.server_port,
        enabled: true,
        label: locale.t("settings.gpu.local_default_label"),
        vram_mode: null,
        remote_url: null,
        on_demand: false,
      });
    }
    const targetNorm = (workerCfg.remote_url ?? "").trim().replace(/\/+$/, "").toLowerCase();
    const existingIdx = next.findIndex(
      (w) =>
        typeof w.remote_url === "string" &&
        w.remote_url.trim().replace(/\/+$/, "").toLowerCase() === targetNorm,
    );
    if (existingIdx >= 0) {
      next[existingIdx] = { ...next[existingIdx], ...workerCfg };
    } else {
      next.push(workerCfg);
    }
    config.gpu_workers = next;
    remoteWorkerTestStates = {};
    await saveGpuWorkersConfig();
  }

  async function handleColabIdleChange(idx: number, minutes: number) {
    const worker = config?.gpu_workers?.[idx];
    if (!worker) return;
    worker.idle_shutdown_minutes = minutes;
    const nextErr = { ...colabActionError };
    delete nextErr[idx];
    colabActionError = nextErr;
    await saveGpuWorkersConfig();
    try {
      await setColabIdleTimeout(idx, minutes);
      void models.refreshWorkers();
    } catch {
      // Runtime may currently be offline; setting is saved locally for when it starts.
    }
  }

  async function handleColabStop(idx: number) {
    colabBusyIdx = idx;
    const nextErr = { ...colabActionError };
    delete nextErr[idx];
    colabActionError = nextErr;
    try {
      await stopColabWorker(idx);
      colabStopConfirmIdx = null;
      await models.refreshWorkers();
    } catch (e: any) {
      colabActionError = { ...colabActionError, [idx]: e?.message ?? String(e) };
    } finally {
      colabBusyIdx = null;
    }
  }

  async function handleTestRemoteWorker(idx: number) {
    const worker = config?.gpu_workers?.[idx];
    const url = (worker?.remote_url ?? "").trim();
    if (!worker || !url) return;
    remoteWorkerTestStates = {
      ...remoteWorkerTestStates,
      [idx]: { testing: true, result: null },
    };
    try {
      const result = await testRemoteWorker(url, worker.auth_token);
      remoteWorkerTestStates = {
        ...remoteWorkerTestStates,
        [idx]: { testing: false, result },
      };
      let changed = false;
      if (result.ok && result.normalized_url && worker.remote_url !== result.normalized_url) {
        worker.remote_url = result.normalized_url;
        changed = true;
      }
      if (result.ok && result.colab_status && worker.provider !== "colab") {
        worker.provider = "colab";
        worker.idle_shutdown_minutes ??= result.colab_status.idle_shutdown_minutes;
        changed = true;
      }
      if (changed) {
        void saveGpuWorkersConfig();
      }
    } catch (e: any) {
      remoteWorkerTestStates = {
        ...remoteWorkerTestStates,
        [idx]: {
          testing: false,
          result: {
            ok: false,
            normalized_url: url,
            error: e?.message ?? String(e),
          },
        },
      };
    }
  }

  async function handleClearQueue() {
    clearQueueBusy = true;
    clearQueueError = null;
    try {
      await clearAllQueues();
      clearQueueDone = true;
      showClearQueueConfirm = false;
      setTimeout(() => (clearQueueDone = false), 3000);
    } catch (e: any) {
      clearQueueError = e?.message ?? String(e);
    } finally {
      clearQueueBusy = false;
    }
  }

  // Mode switching state
  let switchingMode = $state(false);
  /** After a successful switch, which mode we landed in (for status text). */
  let modeSwitchResult = $state<"browser" | "app" | null>(null);
  let showModelManager = $state(false);

  // Queue viewer state (live-polling when settings page is open)
  let queueData = $state<QueueInfo | null>(null);
  let queuePollInterval: ReturnType<typeof setInterval> | null = null;

  async function refreshQueue() {
    try {
      queueData = await getQueue();
    } catch {
      // non-critical
    }
  }

  function startQueuePolling() {
    void refreshQueue();
    queuePollInterval = setInterval(refreshQueue, 3000);
  }

  function stopQueuePolling() {
    if (queuePollInterval !== null) {
      clearInterval(queuePollInterval);
      queuePollInterval = null;
    }
  }

  /** Returns the set of prompt_ids currently in the running list. */
  function runningIds(info: QueueInfo): Set<string> {
    const ids = new Set<string>();
    for (const entry of info.queue_running) {
      const arr = entry as unknown[];
      if (arr.length >= 2 && typeof arr[1] === "string") ids.add(arr[1]);
    }
    return ids;
  }

  let lanAccounts = $state<{ username: string; role: string; online: boolean; created_at: string; last_online: string | null; storage_limit_bytes: number; can_use_modelhub: boolean }[]>([]);
  let lanNewUser = $state("");
  let lanNewPass = $state("");
  let lanAuthError = $state<string | null>(null);
  let lanAuthBusy = $state(false);
  let lanAddresses = $state<string[]>([]);
  let lanHostnameUrl = $state<string | null>(null);
  let lanListening = $state(true);
  type LanFirewallStatus = { state: "unsupported" | "allowed" | "missing" | "blocked" | "unknown"; public_network: boolean; can_fix: boolean };
  let lanFirewall = $state<LanFirewallStatus | null>(null);
  let lanFirewallBusy = $state(false);
  type LanUpnpStatus = {
    state: "off" | "pending" | "mapped" | "failed";
    external_url: string | null;
    error: "not_listening" | "no_router" | "refused" | "port_in_use" | "double_nat" | "unsupported" | null;
  };
  let lanUpnp = $state<LanUpnpStatus | null>(null);
  const lanUpnpErrorKeys: Record<NonNullable<LanUpnpStatus["error"]>, string> = {
    not_listening: "settings.lan.upnp_not_listening",
    no_router: "settings.lan.upnp_no_router",
    refused: "settings.lan.upnp_refused",
    port_in_use: "settings.lan.upnp_port_in_use",
    double_nat: "settings.lan.upnp_double_nat",
    unsupported: "settings.lan.upnp_unsupported",
  };
  let lanFirewallError = $state<string | null>(null);
  const lanFirewallStateKeys: Record<LanFirewallStatus["state"], string> = {
    unsupported: "",
    allowed: "settings.lan.firewall_allowed",
    missing: "settings.lan.firewall_missing",
    blocked: "settings.lan.firewall_blocked",
    unknown: "settings.lan.firewall_unknown",
  };
  let copiedLanUrl = $state<string | null>(null);
  let copiedLanTimer: ReturnType<typeof setTimeout> | undefined;
  let showAddAccountModal = $state(false);

  // Account list: search, sort, and delete modal
  let accountSearch = $state("");
  let accountSort = $state<"name" | "joined" | "last_online">("name");
  let accountSortAsc = $state(true);
  let showDeleteModal = $state(false);
  let deleteTargetUser = $state("");
  let deleteKeepData = $state(true);

  // Account actions modal (per-user)
  let showAccountActionsModal = $state(false);
  let actionsTargetAccount = $state<{ username: string; role: string; online: boolean; created_at: string; last_online: string | null; storage_limit_bytes: number; can_use_modelhub: boolean } | null>(null);

  // Storage limit modal
  let showStorageModal = $state(false);
  let storageTargetUser = $state("");
  let storageInputGB = $state("1");
  let storageError = $state<string | null>(null);
  let storageBusy = $state(false);


  async function applyStorageLimit() {
    storageBusy = true;
    storageError = null;
    try {
      const gb = locale.parseDecimal(storageInputGB);
      if (isNaN(gb) || gb < 0.1 || gb > 100) {
        storageError = locale.t("settings.lan.storage_range_error");
        return;
      }
      const limitBytes = Math.round(gb * 1024 * 1024 * 1024);
      await setStorageLimit(storageTargetUser, limitBytes);
      showStorageModal = false;
      await loadLanAccounts();
    } catch (e: any) {
      storageError = e.message || String(e);
    } finally {
      storageBusy = false;
    }
  }

  function relativeTime(iso: string | null): string {
    if (!iso) return locale.t("settings.lan.time.never");
    const diff = Date.now() - new Date(iso).getTime();
    if (diff < 0 || isNaN(diff)) return locale.t("settings.lan.time.unknown");
    const sec = Math.floor(diff / 1000);
    if (sec < 60) return locale.t("notifications.time.just_now");
    const min = Math.floor(sec / 60);
    if (min < 60) return locale.t("notifications.time.minutes_ago", { min: String(min) });
    const hrs = Math.floor(min / 60);
    if (hrs < 24) return locale.t("notifications.time.hours_ago", { hrs: String(hrs) });
    const days = Math.floor(hrs / 24);
    if (days < 7) return locale.t("notifications.time.days_ago", { days: String(days) });
    const weeks = Math.floor(days / 7);
    if (weeks < 5) return locale.t("settings.lan.time.weeks_ago", { weeks: String(weeks) });
    const months = Math.floor(days / 30);
    if (months < 12) return locale.t("settings.lan.time.months_ago", { months: String(months) });
    return locale.t("settings.lan.time.years_ago", { years: String(Math.floor(days / 365)) });
  }

  const sortedAccounts = $derived.by(() => {
    // Filter by search
    const query = accountSearch.toLowerCase();
    const filtered = query
      ? lanAccounts.filter((a) => a.username.toLowerCase().includes(query))
      : lanAccounts;

    // Partition: online first
    const online = filtered.filter((a) => a.online);
    const offline = filtered.filter((a) => !a.online);

    // Sort helper
    const cmp = (a: typeof lanAccounts[0], b: typeof lanAccounts[0]): number => {
      let v = 0;
      if (accountSort === "name") {
        v = a.username.localeCompare(b.username);
      } else if (accountSort === "joined") {
        v = (a.created_at || "").localeCompare(b.created_at || "");
      } else {
        v = (a.last_online || "").localeCompare(b.last_online || "");
      }
      return accountSortAsc ? v : -v;
    };

    return [...online.sort(cmp), ...offline.sort(cmp)];
  });

  // User self-service password change
  let showChangePasswordForm = $state(false);
  let cpCurrentPass = $state("");
  let cpNewPass1 = $state("");
  let cpNewPass2 = $state("");
  let cpError = $state<string | null>(null);
  let cpSuccess = $state(false);
  let cpBusy = $state(false);

  let usesLegacyPassword = $state(false);
  let legacyPasswordExpired = $state(false);
  let legacyPasswordDeadline = $state<string | null>(null);
  let upgradePass = $state("");
  let upgradeBusy = $state(false);
  let upgradeError = $state<string | null>(null);
  let upgradeSuccess = $state(false);

  function formatLegacyDeadline(iso: string | null): string {
    if (!iso) return "";
    try {
      return new Date(iso).toLocaleDateString(undefined, {
        year: "numeric",
        month: "long",
        day: "numeric",
      });
    } catch {
      return iso;
    }
  }

  async function refreshPasswordSecurityStatus() {
    if (!isBrowserMode) return;
    try {
      const resp = await fetch("/internal-api/_auth/status", {
        headers: authHeaders(),
      });
      if (!resp.ok) return;
      const data = await resp.json();
      usesLegacyPassword = data.uses_legacy_password === true;
      legacyPasswordExpired = data.legacy_password_expired === true;
      legacyPasswordDeadline = data.legacy_password_deadline ?? null;
    } catch (e) {
      console.warn("[settings] failed to read password security status:", e);
    }
  }

  async function upgradePasswordEncryption() {
    if (!upgradePass) {
      upgradeError = locale.t("auth.password_placeholder");
      return;
    }
    upgradeBusy = true;
    upgradeError = null;
    upgradeSuccess = false;
    try {
      const resp = await fetch("/internal-api/_auth/upgrade_password_encryption", {
        method: "POST",
        headers: authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({ password: upgradePass }),
      });
      const data = await resp.json();
      if (!resp.ok) {
        upgradeError = data.error ?? locale.t("auth.upgrade_password_failed");
        return;
      }
      upgradePass = "";
      upgradeSuccess = true;
      usesLegacyPassword = false;
      legacyPasswordExpired = false;
      setTimeout(() => (upgradeSuccess = false), 4000);
    } catch (e) {
      upgradeError = String(e);
    } finally {
      upgradeBusy = false;
    }
  }

  async function changeOwnPassword() {
    if (cpNewPass1.length < 4) { cpError = locale.t("auth.password_min_length"); return; }
    if (cpNewPass1 !== cpNewPass2) { cpError = locale.t("auth.passwords_mismatch"); return; }
    cpBusy = true;
    cpError = null;
    cpSuccess = false;
    try {
      const resp = await fetch("/internal-api/_auth/change_password", {
        method: "POST",
        headers: authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({ current_password: cpCurrentPass, new_password: cpNewPass1 }),
      });
      const data = await resp.json();
      if (!resp.ok) { cpError = data.error ?? locale.t("auth.change_password_failed"); return; }
      cpCurrentPass = "";
      cpNewPass1 = "";
      cpNewPass2 = "";
      cpSuccess = true;
      setTimeout(() => (cpSuccess = false), 4000);
    } catch (e) {
      cpError = String(e);
    } finally {
      cpBusy = false;
    }
  }

  // Admin reset password modal
  let showResetPasswordModal = $state(false);
  let resetTargetUser = $state("");
  let resetTempPass = $state("");
  let resetError = $state<string | null>(null);
  let resetSuccess = $state(false);
  let resetBusy = $state(false);

  async function adminResetPassword() {
    if (resetTempPass.length < 4) { resetError = locale.t("settings.lan.temp_password_min"); return; }
    resetBusy = true;
    resetError = null;
    resetSuccess = false;
    try {
      const resp = await lanRequest("reset_password", { username: resetTargetUser, temp_password: resetTempPass });
      if (!resp.ok) { resetError = resp.data.error ?? locale.t("settings.lan.reset_failed"); return; }
      resetSuccess = true;
      resetTempPass = "";
    } catch (e) {
      resetError = String(e);
    } finally {
      resetBusy = false;
    }
  }

  // About modal & issue report modal
  let showAboutModal = $state(false);
  let showReportModal = $state(false);
  let reportName = $state("");
  let reportEmail = $state("");
  let reportMessage = $state("");

  async function openExternalUrl(url: string) {
    if (isTauri) {
      const { open } = await import("@tauri-apps/plugin-shell");
      await open(url);
    } else {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  }

  function openReportInMail() {
    const subject = encodeURIComponent(locale.t("settings.about.issue_report_subject"));
    const bodyParts = [];
    if (reportName.trim()) bodyParts.push(`Name: ${reportName.trim()}`);
    if (reportEmail.trim()) bodyParts.push(`Email: ${reportEmail.trim()}`);
    if (bodyParts.length) bodyParts.push("");
    bodyParts.push(reportMessage.trim());
    const mailtoUrl = `mailto:blob@mooshieblob.com?subject=${subject}&body=${encodeURIComponent(bodyParts.join("\n"))}`;
    openExternalUrl(mailtoUrl);
    showReportModal = false;
    reportName = "";
    reportEmail = "";
    reportMessage = "";
  }

  async function loadLanAccounts() {
    try {
      const { data } = await lanRequest("accounts");
      const raw = data.accounts ?? [];
      // Normalise: backend now returns {username, role, online, created_at, last_online}
      lanAccounts = raw.map((a: any) =>
        typeof a === "string"
          ? { username: a, role: "user", online: false, created_at: "", last_online: null, storage_limit_bytes: 1024 * 1024 * 1024, can_use_modelhub: false }
          : { username: a.username, role: a.role ?? "user", online: !!a.online, created_at: a.created_at ?? "", last_online: a.last_online ?? null, storage_limit_bytes: a.storage_limit_bytes ?? 1024 * 1024 * 1024, can_use_modelhub: !!a.can_use_modelhub }
      );
    } catch {
      lanAccounts = [];
    }
  }

  async function loadLanInfo() {
    try {
      const { data } = await lanRequest("lan_info");
      lanAddresses = data.addresses ?? [];
      lanHostnameUrl = data.hostname_url ?? null;
      lanListening = data.listening !== false;
      lanUpnp = data.upnp ?? null;
    } catch {
      lanAddresses = [];
      lanHostnameUrl = null;
    }
  }

  async function loadLanFirewall() {
    try {
      const resp = await lanRequest("lan_firewall");
      lanFirewall = resp.ok ? resp.data : null;
    } catch {
      lanFirewall = null;
    }
  }

  /** Add the Windows Firewall rule. Windows shows its admin prompt on this PC. */
  async function allowLanFirewall() {
    lanFirewallBusy = true;
    lanFirewallError = null;
    try {
      const { ok, data } = await lanRequest("lan_firewall_allow");
      if (ok) {
        lanFirewall = data;
      } else {
        lanFirewallError = locale.t(data.code === "cancelled" ? "settings.lan.firewall_cancelled" : "settings.lan.firewall_failed");
      }
    } catch {
      lanFirewallError = locale.t("settings.lan.firewall_failed");
    } finally {
      lanFirewallBusy = false;
    }
  }

  /** Turning LAN access on opens the firewall straight away, so the first
   *  restart doesn't stop on Windows' own prompt (where Cancel blocks the app). */
  async function onLanToggled() {
    if (!config?.lan_enabled) return;
    await loadLanFirewall();
    if (lanFirewall?.can_fix && (lanFirewall.state === "missing" || lanFirewall.state === "blocked")) {
      await allowLanFirewall();
    }
  }

  /** After the router toggle, re-read LAN info until the router has answered. */
  async function onUpnpToggled() {
    await autoSave();
    for (let i = 0; i < 15; i++) {
      await loadLanInfo();
      if (lanUpnp?.state !== "pending") return;
      await new Promise((r) => setTimeout(r, 2000));
    }
  }

  async function copyLanUrl(url: string) {
    try {
      await navigator.clipboard.writeText(url);
    } catch {
      return;
    }
    copiedLanUrl = url;
    clearTimeout(copiedLanTimer);
    copiedLanTimer = setTimeout(() => { copiedLanUrl = null; }, 1500);
  }

  async function createLanAccount() {
    if (!lanNewUser.trim() || lanNewPass.length < 4) {
      lanAuthError = locale.t("settings.lan.account_validation");
      return;
    }
    // Mirrors is_valid_new_username in src-tauri/src/auth.rs.
    if (!/^[A-Za-z0-9_-]{1,32}$/.test(lanNewUser.trim())) {
      lanAuthError = locale.t("settings.lan.username_invalid", { max: 32 });
      return;
    }
    lanAuthBusy = true;
    lanAuthError = null;
    try {
      const resp = await lanRequest("register", { username: lanNewUser.trim(), password: lanNewPass });
      if (!resp.ok) {
        lanAuthError = resp.data.error ?? locale.t("settings.lan.create_failed");
      } else {
        lanNewUser = "";
        lanNewPass = "";
        await loadLanAccounts();
      }
    } catch (e) {
      lanAuthError = String(e);
    } finally {
      lanAuthBusy = false;
    }
  }

  async function deleteLanAccount(username: string, keepData: boolean = false) {
    lanAuthBusy = true;
    lanAuthError = null;
    try {
      const resp = await lanRequest("delete", { username, keep_data: keepData });
      if (!resp.ok) {
        lanAuthError = resp.data.error ?? locale.t("settings.lan.delete_failed");
      } else {
        await loadLanAccounts();
      }
    } catch (e) {
      lanAuthError = String(e);
    } finally {
      lanAuthBusy = false;
    }
  }

  async function toggleAccountRole(username: string, currentRole: string) {
    await setAccountRole(username, currentRole === "moderator" ? "user" : "moderator");
  }

  async function toggleAdminRole(username: string, currentRole: string) {
    await setAccountRole(username, currentRole === "admin" ? "user" : "admin");
  }

  async function setAccountRole(username: string, newRole: string) {
    lanAuthBusy = true;
    lanAuthError = null;
    try {
      const resp = await lanRequest("set_role", { username, role: newRole });
      if (!resp.ok) {
        lanAuthError = resp.data.error ?? locale.t("settings.lan.role_update_failed");
      } else {
        await loadLanAccounts();
      }
    } catch (e) {
      lanAuthError = String(e);
    } finally {
      lanAuthBusy = false;
    }
  }

  async function toggleModelhubAccess(username: string, currentValue: boolean) {
    lanAuthBusy = true;
    lanAuthError = null;
    try {
      const resp = await lanRequest("set_modelhub_access", { username, allowed: !currentValue });
      if (!resp.ok) {
        lanAuthError = resp.data.error ?? locale.t("settings.lan.modelhub_update_failed");
      } else {
        await loadLanAccounts();
      }
    } catch (e) {
      lanAuthError = String(e);
    } finally {
      lanAuthBusy = false;
    }
  }

  async function switchUiMode() {
    if (!config) return;
    switchingMode = true;
    modeSwitchResult = null;
    const newMode = !config.browser_mode;
    console.log("[switchUiMode] isTauri:", isTauri, "isBrowserMode:", isBrowserMode, "config.browser_mode:", config.browser_mode, "newMode:", newMode);
    try {
      if (isTauri && newMode) {
        // App → Browser: call backend to start web server, open browser, hide window
        console.log("[switchUiMode] calling switch_to_browser_mode via Tauri invoke...");
        await ipcInvoke("switch_to_browser_mode");
        console.log("[switchUiMode] switch_to_browser_mode succeeded");
        config.browser_mode = true;
        modeSwitchResult = "browser";
      } else if (isTauri && !newMode) {
        // App mode, user wants to stay in app mode? Shouldn't happen but log it
        console.warn("[switchUiMode] already in app mode (isTauri=true, newMode=false)");
        switchingMode = false;
      } else if (!isTauri && isBrowserMode && !newMode) {
        // Browser → App: show the native Tauri window
        console.log("[switchUiMode] calling switch_to_app_mode via HTTP...");
        const result = await ipcInvoke("switch_to_app_mode");
        console.log("[switchUiMode] switch_to_app_mode result:", JSON.stringify(result));
        config.browser_mode = false;
        modeSwitchResult = "app";
      } else if (!isTauri && isBrowserMode && newMode) {
        // Already in browser mode wanting browser mode? Shouldn't happen
        console.warn("[switchUiMode] already in browser mode");
        switchingMode = false;
      } else {
        console.warn("[switchUiMode] no branch matched — isTauri:", isTauri, "isBrowserMode:", isBrowserMode, "newMode:", newMode);
        switchingMode = false;
      }
    } catch (e) {
      console.error("[switchUiMode] FAILED:", e);
      switchingMode = false;
      modeSwitchResult = null;
    }
  }

  // Gallery path state
  let galleryPathDisplay = $state("");
  let galleryPathSaving = $state(false);
  let galleryPathMessage = $state<string | null>(null);

  async function handleExportLogs() {
    if (isTauri) {
      const { save: saveDialog } = await import("@tauri-apps/plugin-dialog");
      const destination = await saveDialog({
        title: locale.t('settings.about.save_dialog_title'),
        defaultPath: "mooshieui-diagnostics.log",
        filters: [{ name: locale.t("settings.about.log_files_filter"), extensions: ["log", "txt"] }],
      });
      if (!destination) return;
      exportingLogs = true;
      logExportDone = false;
      logExportError = null;
      try {
        await exportLogs(destination);
        logExportDone = true;
        setTimeout(() => (logExportDone = false), 4000);
      } catch (e) {
        logExportError = String(e);
      } finally {
        exportingLogs = false;
      }
      return;
    }
    // Browser/server mode: fetch the diagnostic text and download it client-side.
    exportingLogs = true;
    logExportDone = false;
    logExportError = null;
    try {
      const content = await exportLogsContent();
      const blob = new Blob([content], { type: "text/plain" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "mooshieui-diagnostics.log";
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      logExportDone = true;
      setTimeout(() => (logExportDone = false), 4000);
    } catch (e) {
      logExportError = String(e);
    } finally {
      exportingLogs = false;
    }
  }

  async function handleImportDirectory() {
    const selected = await openDirectoryDialog(locale.t('settings.gallery.import_dialog_title'));
    if (!selected) return;
    importBusy = true;
    importResult = null;
    importError = null;
    try {
      importResult = await importImageDirectory(selected as string);
      if (importResult.imported > 0) {
        await gallery.loadFromDisk();
      }
    } catch (e) {
      importError = String(e);
    } finally {
      importBusy = false;
    }
  }

  /** Save a new linked-folder list, then relist the gallery so it shows (or drops) their images. */
  async function saveLinkedFolders(folders: string[]) {
    if (!config) return;
    linkedFoldersBusy = true;
    try {
      config.linked_gallery_folders = folders;
      await autoSave();
      await gallery.loadFromDisk();
    } finally {
      linkedFoldersBusy = false;
    }
  }

  async function handleAddLinkedFolder() {
    const selected = await openDirectoryDialog(locale.t('settings.gallery.linked_dialog_title'));
    if (!selected) return;
    const current = config?.linked_gallery_folders ?? [];
    if (current.includes(selected)) return;
    await saveLinkedFolders([...current, selected]);
  }

  async function handleRemoveLinkedFolder(folder: string) {
    await saveLinkedFolders((config?.linked_gallery_folders ?? []).filter((f) => f !== folder));
  }

  function commitNsfwKeywords() {
    const keywords = parseNsfwKeywords(nsfwKeywordsText);
    gallery.setNsfwKeywords(keywords);
    nsfwKeywordsText = keywords.join(", ");
  }

  function resetNsfwKeywords() {
    gallery.setNsfwKeywords([...DEFAULT_NSFW_KEYWORDS]);
    nsfwKeywordsText = DEFAULT_NSFW_KEYWORDS.join(", ");
  }

  async function handleBrowseGalleryPath() {
    const selected = await openDirectoryDialog(locale.t('settings.gallery.storage_browse_title'));
    if (!selected) return;
    galleryPathSaving = true;
    galleryPathMessage = null;
    try {
      galleryPathDisplay = await setGalleryPath(selected as string);
      if (config) config.gallery_path = selected as string;
      galleryPathMessage = locale.t('settings.gallery.storage_moved');
      setTimeout(() => (galleryPathMessage = null), 6000);
    } catch (e) {
      galleryPathMessage = String(e);
    } finally {
      galleryPathSaving = false;
    }
  }

  async function handleResetGalleryPath() {
    galleryPathSaving = true;
    galleryPathMessage = null;
    try {
      galleryPathDisplay = await setGalleryPath("");
      if (config) config.gallery_path = null;
      galleryPathMessage = locale.t('settings.gallery.storage_moved');
      setTimeout(() => (galleryPathMessage = null), 6000);
    } catch (e) {
      galleryPathMessage = String(e);
    } finally {
      galleryPathSaving = false;
    }
  }

  // Release notes from GitHub
  let releaseNotes = $state<ReleaseNote[]>([]);
  let releaseNotesLoading = $state(false);
  let releaseNotesError = $state<string | null>(null);

  // Artist image cache
  let cacheClearBusy = $state(false);
  let cacheClearDone = $state(false);
  let cacheClearCount = $state<number | null>(null);

  async function loadCacheCount() {
    const n = await getArtistImageCacheCount();
    cacheClearCount = n >= 0 ? n : null;
  }

  async function handleClearArtistCache() {
    cacheClearBusy = true;
    cacheClearDone = false;
    try {
      await clearArtistImageCache();
      cacheClearCount = 0;
      cacheClearDone = true;
      setTimeout(() => (cacheClearDone = false), 3000);
    } finally {
      cacheClearBusy = false;
    }
  }

  async function loadReleaseNotes() {
    if (releaseNotes.length > 0 || releaseNotesLoading) return;
    releaseNotesLoading = true;
    releaseNotesError = null;
    try {
      releaseNotes = await fetchReleaseNotes();
    } catch (e) {
      releaseNotesError = String(e);
    } finally {
      releaseNotesLoading = false;
    }
  }

  function renderReleaseBody(body: string): string {
    // Strip the repeated installer blurb that appears at the top of every release
    const cleaned = body
      .replace(/\*?\*?One-click installer\*?\*?[\s\S]*?\| \*\*Linux\*\* \| [^\n]+\n?/g, "")
      .replace(/^\s*\|[^\n]*\n?/gm, (match) => {
        // Keep tables that aren't the installer table (already stripped above)
        return match;
      })
      .trim();
    if (!cleaned) return `<p class='text-neutral-500 italic'>${locale.t('settings.about.no_notes_html')}</p>`;
    const html = marked.parse(cleaned, { async: false }) as string;
    return DOMPurify.sanitize(html);
  }

  // Model directory auto-detection
  interface DetectedModelDir {
    path: string;
    tool: string;
    has_checkpoints: boolean;
    has_loras: boolean;
    has_vae: boolean;
  }
  let detectedModelDirs = $state<DetectedModelDir[]>([]);
  let scanningModelDirs = $state(false);

  async function scanForModelDirs() {
    if (!isTauri) return;
    scanningModelDirs = true;
    try {
      const dirs = await ipcInvoke<DetectedModelDir[]>("detect_model_directories");
      // Filter out directories already in config
      const existing = new Set(
        (config?.extra_model_paths ?? "").split("\n").map((p: string) => p.trim()).filter(Boolean)
      );
      detectedModelDirs = dirs.filter((d) => !existing.has(d.path));
    } catch (e) {
      console.warn("Failed to scan for model directories:", e);
      detectedModelDirs = [];
    } finally {
      scanningModelDirs = false;
    }
  }

  // Move installation
  let currentInstallPath = $state("");
  let moveTargetPath = $state("");
  let moving = $state(false);
  let moveProgress = $state("");
  let moveError = $state<string | null>(null);
  let moveSuccess = $state(false);

  async function loadInstallPath() {
    if (!isTauri) return;
    try {
      currentInstallPath = await ipcInvoke<string>("get_install_path");
    } catch (e) {
      console.warn("Failed to load install path:", e);
      currentInstallPath = "";
    }
  }

  async function browseMoveTarget() {
    const selected = await openDirectoryDialog(locale.t('settings.paths.move_dialog_title'));
    if (selected) {
      moveTargetPath = selected;
    }
  }

  async function browseModelDir(i: number) {
    if (!config) return;
    const selected = await openDirectoryDialog(locale.t('settings.paths.model_dir_dialog_title'));
    if (selected) {
      const paths = (config.extra_model_paths ?? "").split("\n");
      paths[i] = selected;
      config.extra_model_paths = paths.join("\n") || null;
      checkRestartNeeded();
    }
  }

  async function browseSaveDir(i: number) {
    const selected = await openDirectoryDialog(locale.t('settings.gallery.browse_save_dir_title'));
    if (selected) {
      const dirs = [...generation.autoSaveDirs];
      dirs[i] = selected;
      generation.autoSaveDirs = dirs;
      generation.saveSettings();
    }
  }

  async function moveInstallation() {
    if (!moveTargetPath.trim()) return;
    moving = true;
    moveError = null;
    moveSuccess = false;
    moveProgress = locale.t("settings.gallery.move_starting");

    const unlisten = await ipcListen("setup:progress", (event: any) => {
      const data = event.payload as { message: string };
      moveProgress = data.message;
    });

    try {
      await ipcInvoke("move_installation", { newPath: moveTargetPath.trim() });
      moveSuccess = true;
      moveProgress = "";
      currentInstallPath = moveTargetPath.trim();
      moveTargetPath = "";
      // Reload config since paths changed
      await loadConfig();
    } catch (e: any) {
      moveError = typeof e === "string" ? e : e.message || locale.t("app.status.unknown_error");
      moveProgress = "";
    } finally {
      moving = false;
      unlisten();
    }
  }

  function addDetectedModelDir(path: string) {
    if (!config) return;
    const current = config.extra_model_paths ?? "";
    const paths = current.split("\n").filter((p: string) => p.trim());
    if (!paths.includes(path)) {
      paths.push(path);
      config.extra_model_paths = paths.join("\n");
      checkRestartNeeded();
    }
    // Remove from detected list
    detectedModelDirs = detectedModelDirs.filter((d) => d.path !== path);
  }

  // Update check state
  type UpdateCheckState = "idle" | "checking" | "available" | "downloading" | "ready" | "ready_to_install" | "up-to-date" | "error";
  type BrowserUpdateMode = "local" | "lan" | "server";
  let updateState = $state<UpdateCheckState>("idle");
  let updateVersion = $state("");
  let updateError = $state("");
  /** Set when apt, dnf, zypper or the AUR owns this install. */
  let managedUpdateCommand = $state("");
  let packageManagerResolved = $state(!isTauri);
  let updateDownloaded = $state(0);
  let updateTotal = $state(0);
  let browserUpdateMode = $state<BrowserUpdateMode>("local");
  let isInstallingReady = $state(false);
  let updateObj: any | null = $state.raw(null);

  const updatePercent = $derived(updateTotal > 0 ? Math.round((updateDownloaded / updateTotal) * 100) : 0);

  $effect(() => {
    if (updateState === "downloading" && updateVersion && updaterPrefs.downloadingVersion === updateVersion) {
      updateDownloaded = updaterPrefs.downloadProgress;
      updateTotal = updaterPrefs.downloadTotal;
    }
  });

  async function refreshBrowserUpdateMode(): Promise<BrowserUpdateMode> {
    let mode: BrowserUpdateMode = "local";
    try {
      const resp = await fetch("/internal-api/_auth/status", {
        headers: authHeaders(),
      });
      if (resp.ok) {
        const data = await resp.json();
        mode = data.server_mode === true ? "server" : data.lan_enabled === true ? "lan" : "local";
      }
    } catch (e) {
      console.warn("[settings] failed to read browser update mode:", e);
    }
    browserUpdateMode = mode;
    return mode;
  }

  async function checkForUpdates() {
    updateState = "checking";
    updateError = "";
    try {
      if (isBrowserMode) {
        updateObj = null;
        await refreshBrowserUpdateMode();
        const resp = await fetch("/internal-api/_check_update", {
          headers: authHeaders(),
        });
        if (!resp.ok) throw new Error(await responseErrorText(resp));
        const data = await resp.json();
        if (data.error) throw new Error(String(data.error));
        if (data.update_available) {
          updateVersion = data.latest_version;
          updateState = "available";
        } else {
          updateState = "up-to-date";
        }
        return;
      }
      if (!isTauri) { updateState = "up-to-date"; return; }
      const update = await checkForAppUpdate();
      if (update) {
        managedUpdateCommand = (await packageManagerUpdateCommand()) ?? "";
        packageManagerResolved = true;
        if (updaterPrefs.installedVersion === update.version) {
          void update.close().catch(() => {});
          updateVersion = update.version;
          updateState = "ready";
          return;
        }
        const cached = updaterPrefs.getDownloadedFor(update.version);
        if (cached) {
          void update.close().catch(() => {});
          updateObj = cached;
          updateVersion = cached.version;
          updateState = managedUpdateCommand ? "available" : "ready_to_install";
          return;
        }
        if (updaterPrefs.downloadingVersion === update.version && updaterPrefs.inFlightPromise) {
          void update.close().catch(() => {});
          updateVersion = update.version;
          updateState = "downloading";
          await updaterPrefs.inFlightPromise;
          const downloaded = updaterPrefs.getDownloadedFor(updateVersion);
          if (downloaded) {
            updateObj = downloaded;
            updateState = managedUpdateCommand ? "available" : "ready_to_install";
          } else if (updaterPrefs.installedVersion === updateVersion) {
            updateState = "ready";
          } else {
            updateState = "available";
          }
          return;
        }
        updateObj = update;
        updateVersion = update.version;
        updateState = "available";
      } else {
        updateState = "up-to-date";
      }
    } catch (e) {
      updateState = "error";
      updateError = isUpdateServerUnreachable(e)
        ? locale.t('settings.about.update_server_unreachable')
        : String(e);
    }
  }

  async function installReadyUpdate() {
    if (!updateObj || isInstallingReady) return;
    isInstallingReady = true;
    if (updateVersion) localStorage.setItem("mooshieui_pending_update", updateVersion);
    try {
      await updateObj.install();
      if (updateVersion) updaterPrefs.markInstalled(updateVersion);
      try { await stopComfyui(); } catch (e) { console.warn("Failed to stop ComfyUI before relaunch:", e); }
      if (isTauri) {
        const { relaunch } = await import("@tauri-apps/plugin-process");
        await relaunch();
      } else {
        window.location.reload();
      }
    } catch (e) {
      localStorage.removeItem("mooshieui_pending_update");
      isInstallingReady = false;
      updateState = "error";
      updateError = String(e);
    }
  }

  async function downloadAndInstallUpdate() {
    if (!updateObj && isBrowserMode && browserUpdateMode === "local") {
      updateState = "checking";
      updateError = "";
      try {
        await ipcInvoke("switch_to_app_mode");
        updateState = "available";
      } catch (e) {
        updateState = "error";
        updateError = String(e);
      }
      return;
    }
    if (updateVersion && updaterPrefs.installedVersion === updateVersion) {
      updateState = "ready";
      return;
    }
    const cached = updateVersion ? updaterPrefs.getDownloadedFor(updateVersion) : null;
    if (cached) {
      updateObj = cached;
      await installReadyUpdate();
      return;
    }
    if (updateVersion && updaterPrefs.downloadingVersion === updateVersion && updaterPrefs.inFlightPromise) {
      updateState = "downloading";
      try {
        await updaterPrefs.inFlightPromise;
        const downloaded = updaterPrefs.getDownloadedFor(updateVersion);
        if (downloaded) {
          updateObj = downloaded;
          updateState = "ready_to_install";
        }
      } catch (e) {
        updateState = "error";
        updateError = String(e);
      }
      return;
    }
    if (!updateObj) return;
    const activeUpdate = updateObj;
    const targetVersion = updateVersion || activeUpdate.version;
    updateState = "downloading";
    const runPromise = (async () => {
      await activeUpdate.downloadAndInstall((event: DownloadEvent) => {
        if (event.event === "Started") {
          updateTotal = event.data.contentLength ?? 0;
          updateDownloaded = 0;
          updaterPrefs.updateProgress(0, updateTotal);
        } else if (event.event === "Progress") {
          updateDownloaded += event.data.chunkLength;
          updaterPrefs.updateProgress(updateDownloaded);
        } else if (event.event === "Finished") {
          updateState = "ready";
        }
      });
      // Record the expected version so UpdateNotification can verify on the
      // next launch that the update actually applied (mirrors the banner path).
      if (targetVersion) {
        localStorage.setItem("mooshieui_pending_update", targetVersion);
        updaterPrefs.markInstalled(targetVersion);
      }
      updateState = "ready";
    })();

    updaterPrefs.startDownload(targetVersion, runPromise);
    try {
      await runPromise;
    } catch (e) {
      updaterPrefs.clearDownloaded(targetVersion);
      updateState = "error";
      updateError = String(e);
    }
  }
  // Active settings category (sidebar), persisted across tab switches
  const ACTIVE_CATEGORY_KEY = "mooshieui.settings.activeCategory.v1";
  let activeCategory = $state(loadActiveCategory());

  function loadActiveCategory(): string {
    try { return localStorage.getItem(ACTIVE_CATEGORY_KEY) ?? ""; } catch { return ""; }
  }

  function selectCategory(key: string) {
    activeCategory = key;
    try { localStorage.setItem(ACTIVE_CATEGORY_KEY, key); } catch {}
    settingsScrollEl?.scrollTo({ top: 0 });
  }

  const sections = [
    { key: "appMode", labelKey: "settings.sections.app_mode", keywords: "browser app mode desktop native window web switch ui trust localhost proxy sign in lan network remote access share phone ip address local mooshieui.local firewall" },
    { key: "connection", labelKey: "settings.sections.connection", keywords: "server mode url port remote autolaunch" },
    { key: "appearance", labelKey: "settings.sections.appearance", keywords: "theme dark light font scale palette custom create logo background branding import export color experimental 3d idol splat image to 3d multi character precise reference bleed isolate" },
    { key: "performance", labelKey: "settings.sections.performance", keywords: "vram mode high low normal keep alive close attention backend sage flash" },
    { key: "quality", labelKey: "settings.sections.quality", keywords: "quality tags auto masterpiece best quality anima illustrious noobai pony nanosaur positive negative prompt" },
    { key: "gpu", labelKey: "settings.sections.gpu", keywords: "gpu vram worker backend multi status utilization temperature power nvidia" },
    { key: "models", labelKey: "settings.sections.models", keywords: "models manage delete move lora checkpoint vae upscaler controlnet" },
    { key: "modelRequests", labelKey: "settings.sections.model_requests", keywords: "model requests approve deny pending download civitai hub" },
    { key: "paths", labelKey: "settings.sections.paths", keywords: "comfyui install venv python cli arguments extra args shared model directory models" },
    { key: "notifications", labelKey: "settings.sections.notifications", keywords: "notification desktop os system toast alert sound unfocused background window focus" },
    { key: "shortcuts", labelKey: "settings.sections.shortcuts", keywords: "keyboard shortcuts hotkeys keybindings cheat sheet modal customize reset" },
    { key: "gallery", labelKey: "settings.sections.gallery", keywords: "gallery storage location import images output directory swarmui comfyui external folder manual save mode save directory artist cache clear anima preview upscale pre-upscale before base" },
    { key: "autocomplete", labelKey: "settings.sections.autocomplete", keywords: "tags taglist suggestions results url upload csv json danbooru" },
    { key: "interrogator", labelKey: "settings.sections.interrogator", keywords: "interrogate tags tagger threshold confidence onnx model wd eva02 vit swinv2 convnext download delete disk space artist kaloscope saved characters detect llm match" },
    { key: "prompt_assistant", labelKey: "settings.sections.prompt_assistant", keywords: "llm prompt enhance compose model gguf ai assistant" },
    { key: "mcp", labelKey: "settings.sections.mcp", keywords: "mcp model context protocol ai assistant agent claude code desktop cursor codex automation api token tools" },
    { key: "extension", labelKey: "settings.sections.extension", keywords: "browser extension chrome firefox edge bridge token port context menu badge civitai booru" },
    { key: "civitai", labelKey: "settings.sections.civitai", keywords: "civitai api key proxy socks5 metadata model hub image fetch download authentication" },
    { key: "huggingface", labelKey: "settings.sections.huggingface", keywords: "huggingface hf token api key gated models model hub download authentication" },
    { key: "novelai", labelKey: "settings.sections.novelai", keywords: "novelai nai api key anlas opus subscription cloud remote generation persistent token allowance balance usage show multi character precise reference bleed isolate" },
    { key: "cloud", labelKey: "settings.sections.cloud", keywords: "cloud voice video elevenlabs fal segmind seedance api key tts speech anime scene" },
    { key: "queue", labelKey: "settings.sections.queue", keywords: "queue position pending running cancel clear jobs users order wait" },
    { key: "account", labelKey: "settings.account", keywords: "account password username display name login logout users lan accounts admin moderator role security migration" },
    { key: "about", labelKey: "settings.sections.about", keywords: "version update check updates automatic auto background about troubleshooting logs export diagnostic github report issue backup restore zip import" },
    { key: "developer", labelKey: "settings.developer.title", keywords: "developer dev mode debug unlock" },
  ];

  function sectionVisible(key: string): boolean {
    if (!search.trim()) return true;
    const s = sections.find((sec) => sec.key === key);
    if (!s) return false;
    const q = search.toLowerCase();
    return locale.t(s.labelKey).toLowerCase().includes(q) || s.keywords.includes(q);
  }

  // Role / mode gate per category. Mirrors the guards on each section block below.
  function categoryAllowed(key: string): boolean {
    switch (key) {
      case "appMode": return isAdmin && !mobileFriendly;
      // The MCP token is a key to the owner's queue and gallery.
      case "mcp":
      case "extension":
      case "connection":
      case "performance":
      case "paths": return isAdmin;
      case "models":
      case "modelRequests":
      // Installing, deleting and unloading the shared local LLM is server
      // management (the backend refuses it to regular accounts).
      case "prompt_assistant":
      case "civitai":
      case "huggingface": return canManageServer;
      // NovelAI is per-account now: every user manages their own key.
      case "novelai": return true;
      // Cloud voice and video keys are per-account too.
      case "cloud": return true;
      case "account": return isBrowserMode && (!isAdmin || usesLegacyPassword);
      case "developer": return generation.devModeUnlocked;
      default: return true;
    }
  }

  const visibleCategories = $derived(sections.filter((sec) => categoryAllowed(sec.key) && sectionVisible(sec.key)));

  // Keep the selection on a category the user can actually see (role change, search filter, stale localStorage).
  $effect(() => {
    const keys = visibleCategories.map((sec) => sec.key);
    if (keys.length > 0 && !keys.includes(activeCategory)) activeCategory = keys[0];
  });

  $effect(() => {
    const req = requestedCategory;
    if (req && categoryAllowed(req.key)) {
      selectCategory(req.key);
    }
  });

  const shortcutIsMac =
    typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);
  const shortcutScopeLabelKey: Record<ShortcutScope, string> = {
    global: "shortcuts.scope.global",
    generate: "shortcuts.scope.generate",
    gallery: "shortcuts.scope.gallery",
    lightbox: "shortcuts.scope.lightbox",
    canvas: "shortcuts.scope.canvas",
    prompt: "shortcuts.scope.prompt",
    comic: "shortcuts.scope.comic",
  };
  let recordingShortcutId = $state<string | null>(null);
  let pendingShortcutConflict = $state<{
    actionId: string;
    combo: string;
    conflict: ShortcutConflict;
  } | null>(null);

  function startRecordingShortcut(id: string) {
    recordingShortcutId = id;
    pendingShortcutConflict = null;
  }

  function handleShortcutRecordKeydown(e: KeyboardEvent) {
    if (!recordingShortcutId) return;
    e.preventDefault();
    e.stopPropagation();

    if (e.key === "Escape" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
      recordingShortcutId = null;
      return;
    }

    const combo = normalizeCombo(e);
    if (!combo) return;

    const actionId = recordingShortcutId;
    recordingShortcutId = null;
    const conflict = detectConflict(actionId, combo, shortcuts.customBindings);
    if (conflict) {
      pendingShortcutConflict = { actionId, combo, conflict };
      return;
    }
    shortcuts.setBinding(actionId, combo);
  }

  $effect(() => {
    if (!recordingShortcutId) return;
    const handler = (e: KeyboardEvent) => handleShortcutRecordKeydown(e);
    window.addEventListener("keydown", handler, true);
    return () => window.removeEventListener("keydown", handler, true);
  });

  // Track original values for restart-needing settings
  let originalUrl = "";
  let originalPort = 0;
  let originalMode = "";
  let originalVramMode = "";
  let originalAttentionBackend = "";
  let originalComfyKitchenTriton = false;
  let originalExtraArgs = "";
  let originalModelPaths = "";
  let originalPreviewMethod = "auto";
  let originalReserveVramGb = 0;

  async function loadConfig() {
    config = await getConfig();
    if (!Array.isArray(config.theme_profiles)) config.theme_profiles = [];
    config.theme_profile_id ??= null;
    if (
      config.theme_profile_id &&
      !config.theme_profiles.some((profile) => profile.id === config!.theme_profile_id)
    ) {
      config.theme_profile_id = null;
    }
    // Migrate CivitAI API key from ModelHub localStorage if not already in config.
    // A non-admin sees a stored key only as `civitai_api_key_configured`, and
    // must not overwrite it with a stale local copy.
    if (!config.civitai_api_key && !config.civitai_api_key_configured) {
      try {
        const lsKey = localStorage.getItem("mooshieui.civitai.apiKey.v1");
        if (lsKey) {
          config.civitai_api_key = lsKey;
          await updateConfig(config);
        }
      } catch { /* ignore */ }
    }
    // The frontend store owns manual save mode; keep the cached config in step
    // so the next autoSave() does not push a stale mirror back to Rust.
    config.manual_save_mode = generation.manualSaveMode;
    config.preview_method ??= "auto";
    config.reserve_vram_gb ??= 0;
    config.restart_on_oom ??= false;
    snapshotRestartFields();
    try {
      applyTheme(config);
    } catch (e) {
      console.error("Failed to apply theme from config:", e);
    }
  }

  // NovelAI key entry. Held locally rather than in `config` because the key is
  // redacted out of the config a browser client receives, so `config` can never
  // be the source of truth for this field.
  let novelaiKeyInput = $state("");
  /** The NovelAI field holds an environment variable name, not a key. */
  let novelaiEnvMode = $state(false);
  /**
   * The CivitAI field's mode. `null` until the user flips it, so it opens in
   * variable mode when the stored key already names one.
   */
  let civitaiEnvChoice = $state<boolean | null>(null);
  const civitaiEnvMode = $derived(civitaiEnvChoice ?? isEnvRef(config?.civitai_api_key));

  function isValidCivitaiProxy(raw: string | null | undefined): boolean {
    const trimmed = raw?.trim() ?? "";
    if (!trimmed) return true;
    try {
      const parsed = new URL(trimmed);
      return (
        ["http:", "https:", "socks5:", "socks5h:"].includes(parsed.protocol) &&
        Boolean(parsed.hostname)
      );
    } catch {
      return false;
    }
  }
  const civitaiProxyInvalid = $derived(!isValidCivitaiProxy(config?.civitai_proxy));
  let hfTokenInput = $state("");
  let hfEnvMode = $state(false);
  let hfTokenSaving = $state(false);
  let hfTokenError = $state<string | null>(null);
  let hfTokenSaved = $state(false);

  async function saveHfToken(clear = false) {
    const token = clear ? "" : (toStoredKey(hfTokenInput, hfEnvMode) ?? "");
    hfTokenSaving = true;
    hfTokenError = null;
    hfTokenSaved = false;
    try {
      const configured = await setHfToken(token);
      if (config) {
        config.hf_token = null;
        config.hf_token_configured = configured;
      }
      hfTokenInput = "";
      hfEnvMode = false;
      hfTokenSaved = !clear && configured;
      void keyEnv.refresh();
    } catch (e) {
      hfTokenError = e instanceof Error ? e.message : String(e);
    } finally {
      hfTokenSaving = false;
    }
  }

  let novelaiKeySaving = $state(false);
  let novelaiKeyError = $state<string | null>(null);

  /**
   * Save or clear the NovelAI key.
   *
   * Not `autoSave()`: `preserve_secrets()` keeps the stored key when a config
   * write omits it, which is what stops a browser client blanking the key it
   * cannot see. Clearing therefore has to go through the dedicated command.
   */
  async function saveNovelaiKey() {
    const key = toStoredKey(novelaiKeyInput, novelaiEnvMode);
    novelaiKeySaving = true;
    novelaiKeyError = null;
    try {
      await novelai.setApiKey(key);
      // Our local copy predates the save. Any later unrelated autoSave() would
      // otherwise push the old key state back into the config cache, and the
      // next ModelSelector mount would read it as "no key".
      if (config) {
        config.novelai_api_key = null;
        config.novelai_api_key_configured = novelai.apiKeyConfigured;
      }
      // Never keep the secret in component state once it is stored.
      novelaiKeyInput = "";
      novelaiEnvMode = false;
      void keyEnv.refresh();
    } catch (e) {
      novelaiKeyError = e instanceof Error ? e.message : String(e);
    } finally {
      novelaiKeySaving = false;
    }
  }

  async function refreshAttentionStatus() {
    if (!config) return;
    attentionStatusLoading = true;
    attentionStatusError = null;
    attentionStatusVenvPath = config.venv_path;
    try {
      attentionStatus = await checkAttentionBackend();
    } catch (e: any) {
      attentionStatusError = typeof e === "string" ? e : e.message || locale.t("settings.attention.check_failed");
    } finally {
      attentionStatusLoading = false;
    }
  }

  /**
   * Load the installed ComfyUI version and whether the pinned target is newer.
   * Goes through the shared store so the sidebar badge and this card cannot
   * disagree after an update finishes on either side.
   */
  async function refreshComfyuiVersion() {
    // `refresh()` swallows its own errors and leaves `info` null, which hides
    // the card the same way the old local try/catch did.
    await comfyuiUpdate.refresh();
    if (!isBrowserMode) {
      try {
        comfyuiSnapshots = await getComfyuiSnapshots();
      } catch {
        comfyuiSnapshots = [];
      }
    }
  }

  function formatSnapshotDate(unixSeconds: number): string {
    if (!unixSeconds) return "-";
    return new Date(unixSeconds * 1000).toLocaleString();
  }

  async function handleComfyuiRollback(snapshotId: string) {
    if (comfyuiUpdateBusy) return;
    confirmRollbackId = null;
    comfyuiRollingBack = true;
    comfyuiRollbackError = null;
    comfyuiRollbackProgress = locale.t("settings.performance.comfyui_rollback_starting");
    const unlisten = await ipcListen("setup:progress", (event: any) => {
      const data = event.payload as { message?: string };
      if (data?.message) comfyuiRollbackProgress = data.message;
    });
    try {
      await rollbackComfyui(snapshotId);
      await startComfyui();
      await refreshComfyuiVersion();
    } catch (e: any) {
      comfyuiRollbackError =
        typeof e === "string" ? e : e.message || locale.t("settings.performance.comfyui_rollback_failed");
    } finally {
      comfyuiRollingBack = false;
      comfyuiRollbackProgress = null;
      unlisten();
    }
  }

  /**
   * Update ComfyUI via the shared `comfyuiUpdate` store so Settings, the
   * sidebar badge, and startup auto-update share one lock and progress stream.
   */
  async function handleComfyuiUpdate() {
    if (comfyuiUpdateBusy) return;
    comfyuiRollbackError = null;
    const ok = await comfyuiUpdate.update();
    if (ok) {
      await refreshComfyuiVersion();
    }
  }

  async function initSettings() {
    loading = true;
    settingsLoadError = null;
    try {
      await loadConfig();
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      settingsLoadError = message;
      error = locale.t("settings.error.load_config", { message });
      config = null;
    } finally {
      loading = false;
    }
  }

  // Interrogator model picker. The list is the backend's curated registry plus
  // custom models and a per-model "already on disk" flag, so it has to be
  // re-read after any add/remove/delete.
  let interrogatorModels = $state<InterrogatorModelStatus[]>([]);
  let deletingInterrogatorModel = $state<string | null>(null);
  let addingCustomModel = $state(false);
  let customModelPathInput = $state("");
  let addCustomModelError = $state<string | null>(null);

  async function loadInterrogatorModels() {
    try {
      interrogatorModels = await listInterrogatorModels();
    } catch {
      interrogatorModels = [];
    }
  }

  async function removeInterrogatorModel(modelId: string) {
    deletingInterrogatorModel = modelId;
    try {
      await deleteInterrogatorModel(modelId);
      await loadInterrogatorModels();
    } catch {
      // Leave the list as-is; the badge still reflects what is actually on disk
      // the next time the list reloads.
    } finally {
      deletingInterrogatorModel = null;
    }
  }

  async function removeCustomModel(id: string) {
    deletingInterrogatorModel = id;
    try {
      await removeCustomInterrogatorModel(id);
      await loadInterrogatorModels();
    } catch {
      // leave as-is
    } finally {
      deletingInterrogatorModel = null;
    }
  }

  async function addCustomModelFromDialog() {
    const path = await openDirectoryDialog(locale.t('settings.interrogator.add_custom_dialog_title'));
    if (!path) return;
    addingCustomModel = true;
    addCustomModelError = null;
    try {
      await addCustomInterrogatorModel(path);
      await loadInterrogatorModels();
    } catch (e) {
      addCustomModelError = String(e);
    } finally {
      addingCustomModel = false;
    }
  }

  async function addCustomModelFromPath() {
    const path = customModelPathInput.trim();
    if (!path) return;
    addingCustomModel = true;
    addCustomModelError = null;
    try {
      await addCustomInterrogatorModel(path);
      customModelPathInput = "";
      await loadInterrogatorModels();
    } catch (e) {
      addCustomModelError = String(e);
    } finally {
      addingCustomModel = false;
    }
  }

  onMount(() => {
    void loadInterrogatorModels();
    void initSettings().then(() => {
      void refreshAttentionStatus();
    });
    // Drives the "key set" readout, and the NovelAI models in the dropdown.
    // The account record follows only when a key exists, so opening Settings
    // without one never calls NovelAI.
    void novelai.refresh().then(() => novelai.refreshSubscription());
    // The in-app ComfyUI updater is desktop-only (hosted/browser ships ComfyUI
    // in the image), so only probe the installed version off-browser.
    if (!isBrowserMode) void refreshComfyuiVersion();
    loadInstallPath();
    // Host path, shown (and served) to the admin only.
    if (isAdmin) getGalleryPath().then(p => { galleryPathDisplay = p; }).catch(() => {});
    void loadCacheCount();
    if (isBrowserMode) {
      loadLanAccounts();
      loadLanInfo();
      void loadLanFirewall();
      void refreshPasswordSecurityStatus();
    } else if (isTauri) {
      // The desktop window manages LAN access in-process (lanRequest).
      loadLanAccounts();
      loadLanInfo();
      void loadLanFirewall();
      void packageManagerUpdateCommand()
        .then((cmd) => {
          managedUpdateCommand = cmd ?? "";
        })
        .finally(() => {
          packageManagerResolved = true;
        });
    }
    startQueuePolling();
  });

  onDestroy(() => {
    stopQueuePolling();
    clearTimeout(copiedLanTimer);
  });

  // Poll account list every 10s to refresh online/offline indicators (admin/mod).
  $effect(() => {
    if (!(isBrowserMode || (isTauri && config?.lan_enabled)) || !canManageServer) return;
    const id = setInterval(loadLanAccounts, 10_000);
    return () => clearInterval(id);
  });

  function snapshotRestartFields() {
    if (!config) return;
    originalUrl = config.server_url;
    originalPort = config.server_port;
    originalMode = config.server_mode;
    originalVramMode = config.vram_mode;
    originalAttentionBackend = config.attention_backend;
    originalComfyKitchenTriton = config.comfy_kitchen_triton;
    originalExtraArgs = config.extra_args.join(" ");
    originalModelPaths = config.extra_model_paths ?? "";
    originalPreviewMethod = config.preview_method ?? "auto";
    originalReserveVramGb = Number(config.reserve_vram_gb ?? 0);
  }

  function checkRestartNeeded() {
    if (!config) return;
    restartNeeded =
      config.server_url !== originalUrl ||
      config.server_port !== originalPort ||
      config.server_mode !== originalMode ||
      config.vram_mode !== originalVramMode ||
      config.attention_backend !== originalAttentionBackend ||
      config.comfy_kitchen_triton !== originalComfyKitchenTriton ||
      config.extra_args.join(" ") !== originalExtraArgs ||
      (config.extra_model_paths ?? "") !== originalModelPaths ||
      (config.preview_method ?? "auto") !== originalPreviewMethod ||
      Number(config.reserve_vram_gb ?? 0) !== originalReserveVramGb;
  }

  /** Auto-save for sliders, dropdowns, checkboxes — fires immediately on change. */
  async function autoSave() {
    if (!config) return;
    checkRestartNeeded();
    applyTheme(config);
    try {
      await updateConfig(config);
    } catch (e) {
      error = locale.t("settings.error.save", { error: String(e) });
    }
  }

  /**
   * Mirror an LLM provider mutation back into the cached config.
   *
   * The provider commands write Rust config directly, so this snapshot goes
   * stale the moment one runs. Rust's `preserve_secrets` keeps the whole
   * provider row (key, sign-in session, provider, base URL, model, xAI client)
   * as the server has it on every full-config save, so this only keeps the
   * local copy honest, and `enabled` is the one field autoSave() does carry.
   */
  function onProviderState(next: LlmProviderState) {
    if (!config) return;
    config.llm_provider = next.provider;
    config.llm_external_base_url = next.base_url;
    config.llm_external_model = next.model;
    config.llm_fallback_models = next.fallback_models;
    config.llm_openrouter_preset = next.openrouter_preset;
    config.llm_external_enabled = next.enabled;
    // Not secret, so unlike the key these do reach the snapshot and would be
    // reverted by a later autosave if they were left unmirrored.
    config.llm_xai_client_id = next.xai_client_id;
    config.llm_xai_scope = next.xai_scope;
  }

  $effect(() => {
    const next = promptAssistant.provider;
    if (!next) return;
    untrack(() => {
      if (config) onProviderState(next);
    });
  });

  const resolvedModelTier = $derived(
    resolveLlmModelTier({
      setting: config?.llm_model_tier ?? "auto",
      usesExternal: promptAssistant.usesExternal,
      provider: promptAssistant.provider?.provider,
      baseUrl: promptAssistant.provider?.base_url,
      model: promptAssistant.provider?.model,
      localModelId: promptAssistant.activeLocalModelId,
    }),
  );

  /** Install a different attention backend and update config. */
  async function handleAttentionChange(backend: string) {
    if (!config || attentionInstalling) return;
    const previousBackend = config.attention_backend;
    attentionError = null;
    attentionInstalling = true;
    try {
      await installAttentionBackend(backend);
      config.attention_backend = backend;
      checkRestartNeeded();
    } catch (e: any) {
      attentionError = typeof e === "string" ? e : e.message || locale.t("settings.attention.install_failed");
      config.attention_backend = previousBackend;
    } finally {
      attentionInstalling = false;
      void refreshAttentionStatus();
    }
  }

  /** Look up the capability record for a backend value from the current status. */
  function backendSupport(value: string): BackendSupport | null {
    return attentionStatus?.support.find((s) => s.backend === value) ?? null;
  }

  /** Whether a backend option should be disabled (unsupported on this machine). */
  function backendBlocked(value: string): boolean {
    if (value === "default") return false;
    // Until status loads, don't pre-disable — the install preflight is the backstop.
    if (!attentionStatus) return false;
    return backendSupport(value)?.supported === false;
  }

  /** Human-readable display label for a backend value (reuses existing option keys). */
  function backendLabel(value: string): string {
    return locale.t(`settings.performance.attention_${value}`);
  }

  /** Map a BackendSupport reason code to a localized reason string. */
  function backendReason(s: BackendSupport): string {
    switch (s.reason) {
      case "no_nvidia_gpu":
        return locale.t("settings.performance.attention_requires_nvidia");
      case "compute_capability":
        return locale.t("settings.performance.attention_requires_cc", {
          min: s.min_cc != null ? s.min_cc.toFixed(1) : "?",
          detected:
            attentionStatus?.compute_capability != null
              ? attentionStatus.compute_capability.toFixed(1)
              : locale.t("settings.performance.attention_not_detected"),
        });
      case "nvcc_missing":
        return locale.t("settings.performance.attention_requires_nvcc");
      case "comfy_kitchen_unavailable":
        return locale.t("settings.performance.attention_requires_comfy_kitchen");
      default:
        return "";
    }
  }

  /** Manual save for text inputs — triggered by Save button. */
  async function save() {
    if (!config) return;
    saving = true;
    error = null;
    try {
      await updateConfig(config);
      saved = true;
      snapshotRestartFields();
      checkRestartNeeded();
      void refreshAttentionStatus();
      setTimeout(() => (saved = false), 2000);
    } catch (e) {
      error = locale.t("settings.error.save", { error: String(e) });
    } finally {
      saving = false;
    }
  }

  function applyFontScale(scale: number) {
    document.documentElement.style.setProperty("--font-scale", String(scale));
  }

  function normalizeHexColor(input: string): string | null {
    const value = input.trim().replace(/^#/, "");
    if (/^[0-9a-fA-F]{6}$/.test(value)) return `#${value.toLowerCase()}`;
    if (/^[0-9a-fA-F]{3}$/.test(value)) {
      const expanded = value.split("").map((char) => `${char}${char}`).join("");
      return `#${expanded.toLowerCase()}`;
    }
    return null;
  }

  function updateDraftTone(mode: "dark" | "light", key: keyof ThemeTone, value: string) {
    const normalized = normalizeHexColor(value);
    if (!normalized) return;
    if (mode === "dark") {
      draftThemeDark = { ...draftThemeDark, [key]: normalized };
      if (draftToneLinked[key]) draftThemeLight = { ...draftThemeLight, [key]: normalized };
    } else {
      draftThemeLight = { ...draftThemeLight, [key]: normalized };
      if (draftToneLinked[key]) draftThemeDark = { ...draftThemeDark, [key]: normalized };
    }
  }

  function resetThemeCreatorDraft() {
    draftEditingProfileId = null;
    draftThemeName = newThemeName.trim() || locale.t("settings.appearance.custom_theme_default");
    draftThemeDark = { ...DEFAULT_THEME_TONE_DARK };
    draftThemeLight = { ...DEFAULT_THEME_TONE_LIGHT };
    draftThemeBackgroundImage = null;
    draftThemeBackgroundFade = 0.65;
    draftThemeHideBranding = false;
    draftThemeLogoImage = null;
    draftToneLinked = { main: true, sub: true, trim: true, background: true, text: true };
  }

  function openThemeCreatorModal() {
    resetThemeCreatorDraft();
    showThemeCreatorModal = true;
  }

  function openThemeEditorModal() {
    const profile = activeThemeProfile;
    if (!profile) return;
    draftEditingProfileId = profile.id;
    draftThemeName = profile.name;
    draftThemeDark = { ...profile.dark };
    draftThemeLight = { ...profile.light };
    draftThemeBackgroundImage = profile.background_image;
    draftThemeBackgroundFade = profile.background_fade;
    draftThemeHideBranding = profile.hide_branding;
    draftThemeLogoImage = profile.logo_image;
    draftToneLinked = { main: false, sub: false, trim: false, background: false, text: false };
    showThemeCreatorModal = true;
  }

  function createThemeProfileFromDraft() {
    if (!config) return;
    const profile: ThemeProfile = {
      id: draftEditingProfileId ?? `theme_${Date.now()}`,
      name: draftThemeName.trim() || locale.t("settings.appearance.custom_theme_default"),
      palette: "custom",
      dark: { ...draftThemeDark },
      light: { ...draftThemeLight },
      background_image: draftThemeBackgroundImage,
      background_fade: draftThemeBackgroundFade,
      logo_image: draftThemeLogoImage,
      hide_branding: draftThemeHideBranding,
    };

    if (draftEditingProfileId) {
      config.theme_profiles = config.theme_profiles.map((existing) =>
        existing.id === draftEditingProfileId ? profile : existing,
      );
      config.theme_profile_id = draftEditingProfileId;
    } else {
      config.theme_profiles = [...config.theme_profiles, profile];
      config.theme_profile_id = profile.id;
    }

    newThemeName = profile.name;
    showThemeCreatorModal = false;
    draftEditingProfileId = null;
    applyTheme(config);
    void autoSave();
  }

  function openLogoCropper(dataUrl: string, target: "draft" | "active") {
    pendingLogoDataUrl = dataUrl;
    logoCropZoom = 1;
    logoCropPanX = 0;
    logoCropPanY = 0;
    logoCropTarget = target;
    showLogoCropModal = true;
  }

  async function cropSquareLogo(dataUrl: string, zoom: number, panX: number, panY: number): Promise<string> {
    return new Promise((resolve, reject) => {
      const image = new Image();
      image.onload = () => {
        const sourceWidth = image.naturalWidth;
        const sourceHeight = image.naturalHeight;
        const minSide = Math.min(sourceWidth, sourceHeight);
        const safeZoom = Math.max(1, Math.min(3, zoom));
        const cropSize = minSide / safeZoom;
        const maxX = Math.max(0, (sourceWidth - cropSize) / 2);
        const maxY = Math.max(0, (sourceHeight - cropSize) / 2);
        const srcX = (sourceWidth - cropSize) / 2 + panX * maxX;
        const srcY = (sourceHeight - cropSize) / 2 + panY * maxY;

        const canvas = document.createElement("canvas");
        canvas.width = 512;
        canvas.height = 512;
        const context = canvas.getContext("2d");
        if (!context) {
          reject(new Error("Failed to create crop canvas."));
          return;
        }
        context.imageSmoothingEnabled = true;
        context.imageSmoothingQuality = "high";
        context.drawImage(image, srcX, srcY, cropSize, cropSize, 0, 0, 512, 512);
        resolve(canvas.toDataURL("image/png"));
      };
      image.onerror = () => reject(new Error("Failed to decode selected image."));
      image.src = dataUrl;
    });
  }

  async function confirmLogoCrop() {
    if (!pendingLogoDataUrl) return;
    try {
      const cropped = await cropSquareLogo(pendingLogoDataUrl, logoCropZoom, logoCropPanX, logoCropPanY);
      if (logoCropTarget === "draft") {
        draftThemeLogoImage = cropped;
      } else {
        const profile = activeThemeProfile;
        if (!profile) return;
        profile.logo_image = cropped;
        void autoSave();
      }
      showLogoCropModal = false;
      pendingLogoDataUrl = null;
    } catch (err) {
      themeImportError = String((err as Error)?.message ?? err);
    }
  }

  function addThemeProfile() {
    openThemeCreatorModal();
  }

  function removeActiveThemeProfile() {
    if (!config || !config.theme_profile_id) return;
    config.theme_profiles = config.theme_profiles.filter((profile) => profile.id !== config!.theme_profile_id);
    config.theme_profile_id = null;
    void autoSave();
  }

  async function fileToDataUrl(file: File): Promise<string> {
    return await new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result ?? ""));
      reader.onerror = () => reject(reader.error ?? new Error("Failed to read file"));
      reader.readAsDataURL(file);
    });
  }

  async function setProfileImage(kind: "background" | "logo", event: Event) {
    const profile = activeThemeProfile;
    const input = event.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!profile || !file) return;
    const dataUrl = await fileToDataUrl(file);
    if (kind === "background") {
      profile.background_image = dataUrl;
      void autoSave();
    } else {
      openLogoCropper(dataUrl, "active");
    }
    input.value = "";
  }

  async function setDraftThemeImage(kind: "background" | "logo", event: Event) {
    const input = event.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    const dataUrl = await fileToDataUrl(file);
    if (kind === "background") {
      draftThemeBackgroundImage = dataUrl;
    } else {
      openLogoCropper(dataUrl, "draft");
    }
    input.value = "";
  }

  function makeUniqueThemeProfileId(baseId: string, usedIds: Set<string>): string {
    const base = baseId.trim() || `theme_${Date.now()}`;
    if (!usedIds.has(base)) {
      usedIds.add(base);
      return base;
    }

    let suffix = 1;
    let candidate = `${base}_${suffix}`;
    while (usedIds.has(candidate)) {
      suffix += 1;
      candidate = `${base}_${suffix}`;
    }
    usedIds.add(candidate);
    return candidate;
  }

  async function importThemeProfiles(event: Event) {
    if (!config) return;
    themeImportError = null;
    themeImportDone = false;
    const input = event.target as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const parsed = JSON.parse(await file.text()) as { themes?: unknown[] };
      if (!Array.isArray(parsed.themes)) throw new Error(locale.t("settings.appearance.theme_import_invalid"));
      if (parsed.themes.length === 0) throw new Error(locale.t("settings.appearance.theme_import_empty"));
      const existingProfiles = Array.isArray(config.theme_profiles) ? config.theme_profiles : [];
      const usedIds = new Set(existingProfiles.map((profile) => profile.id));
      const imported = parsed.themes.map((theme, index) => {
        const source = (typeof theme === "object" && theme) ? (theme as Partial<ThemeProfile>) : {};
        const dark: Partial<ThemeTone> = source.dark ?? {};
        const light: Partial<ThemeTone> = source.light ?? {};
        return {
          id: makeUniqueThemeProfileId(
            typeof source.id === "string" && source.id.trim() ? source.id : `theme_${Date.now()}_${index}`,
            usedIds,
          ),
          name: typeof source.name === "string" && source.name.trim() ? source.name.trim() : locale.t("settings.appearance.imported_theme", { index: String(index + 1) }),
          palette:
            source.palette === "mooshie" ||
            source.palette === "nord" ||
            source.palette === "solarized" ||
            source.palette === "gruvbox" ||
            source.palette === "catppuccin" ||
            source.palette === "custom"
              ? source.palette
              : "custom",
          dark: {
            main: typeof dark.main === "string" ? dark.main : DEFAULT_THEME_TONE_DARK.main,
            sub: typeof dark.sub === "string" ? dark.sub : DEFAULT_THEME_TONE_DARK.sub,
            trim: typeof dark.trim === "string" ? dark.trim : DEFAULT_THEME_TONE_DARK.trim,
            background: typeof dark.background === "string" ? dark.background : DEFAULT_THEME_TONE_DARK.background,
            text: typeof dark.text === "string" ? dark.text : DEFAULT_THEME_TONE_DARK.text,
          },
          light: {
            main: typeof light.main === "string" ? light.main : DEFAULT_THEME_TONE_LIGHT.main,
            sub: typeof light.sub === "string" ? light.sub : DEFAULT_THEME_TONE_LIGHT.sub,
            trim: typeof light.trim === "string" ? light.trim : DEFAULT_THEME_TONE_LIGHT.trim,
            background: typeof light.background === "string" ? light.background : DEFAULT_THEME_TONE_LIGHT.background,
            text: typeof light.text === "string" ? light.text : DEFAULT_THEME_TONE_LIGHT.text,
          },
          background_image: typeof source.background_image === "string" ? source.background_image : null,
          background_fade:
            typeof source.background_fade === "number" && Number.isFinite(source.background_fade)
              ? Math.max(0, Math.min(1, source.background_fade))
              : 0.65,
          logo_image: typeof source.logo_image === "string" ? source.logo_image : null,
          hide_branding: Boolean(source.hide_branding),
        } satisfies ThemeProfile;
      });
      config.theme_profiles = [...existingProfiles, ...imported];
      config.theme_profile_id = imported[0]?.id ?? null;
      await autoSave();
      themeImportDone = true;
      setTimeout(() => (themeImportDone = false), 2500);
    } catch (error: any) {
      themeImportError = String(error?.message ?? error);
    } finally {
      input.value = "";
    }
  }

  function exportThemeProfiles() {
    if (!config) return;
    themeExportDone = false;
    themeExportError = null;
    try {
      const payload = JSON.stringify({ themes: config.theme_profiles }, null, 2);
      const blob = new Blob([payload], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = "mooshie-themes.json";
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      themeExportDone = true;
      setTimeout(() => (themeExportDone = false), 2500);
    } catch (error: any) {
      themeExportError = String(error?.message ?? error);
    }
  }

  async function restartServer() {
    // Save first so restart picks up latest config
    if (config) {
      try { await updateConfig(config); } catch (e) { console.warn("Failed to save config before restart:", e); }
    }
    restarting = true;
    error = null;
    try {
      connection.connected = false;
      await stopComfyui();
      await startComfyui();
      snapshotRestartFields();
      restartNeeded = false;
    } catch (e) {
      error = locale.t("settings.error.restart", { error: String(e) });
    } finally {
      restarting = false;
    }
  }
</script>

<div class="h-full flex flex-col overflow-hidden">
  <!-- Persistent top bar -->
  {#if config}
    <div class="shrink-0 {mobileFriendly ? 'flex-wrap px-4 gap-x-2 gap-y-2' : 'px-6 gap-3'} py-3 bg-neutral-900 border-b border-neutral-800 flex items-center">
      <h1 class="text-lg font-medium text-neutral-100 shrink-0">{locale.t('settings.title')}</h1>

      <input
        type="text"
        bind:value={search}
        placeholder={locale.t('settings.search_placeholder')}
        class="{mobileFriendly ? 'order-last basis-full py-2' : 'flex-1 py-1.5'} min-w-0 bg-neutral-800 border border-neutral-700 rounded-lg px-3 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
      />

      <div class="ml-auto flex items-center {mobileFriendly ? 'gap-2' : 'gap-3'} shrink-0">
      {#if canManageServer}
      {#if restartNeeded}
        <div class="flex items-center gap-1.5 text-amber-200 text-xs mr-2">
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>
          {locale.t('settings.restart_needed')}
        </div>
      {/if}

      <button
        class="px-3 py-1.5 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-sm transition-colors disabled:opacity-50"
        onclick={save}
        disabled={saving}
      >
        {#if saving}
          {locale.t('settings.saving')}
        {:else if saved}
          {locale.t('settings.saved')}
        {:else}
          {locale.t('settings.save')}
        {/if}
      </button>

      <button
        class="px-3 py-1.5 rounded-lg text-sm transition-colors disabled:opacity-50 {restartNeeded
          ? 'bg-red-700 hover:bg-red-600 text-white animate-pulse'
          : 'bg-neutral-700 hover:bg-neutral-600 text-neutral-100'}"
        onclick={restartServer}
        disabled={restarting}
      >
        {#if restarting}
          {locale.t('settings.restarting')}
        {:else}
          {locale.t('settings.restart_comfyui')}
        {/if}
      </button>
      {/if}
      </div>
    </div>
  {/if}

  <!-- Category sidebar + content pane -->
  <div class="flex-1 flex min-h-0 overflow-hidden">
    {#if !mobileFriendly}
    <aside class="w-52 shrink-0 border-r border-neutral-800 bg-neutral-900/60 p-3 overflow-y-auto">
      <nav class="space-y-0.5" aria-label={locale.t('settings.title')}>
        {#each visibleCategories as cat (cat.key)}
          <button
            type="button"
            onclick={() => selectCategory(cat.key)}
            aria-current={activeCategory === cat.key ? 'page' : undefined}
            class="w-full rounded-lg px-3 py-2 text-left text-sm transition-colors {activeCategory === cat.key
              ? 'bg-indigo-600 text-white font-medium shadow-sm'
              : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100'}"
          >
            {locale.t(cat.labelKey)}
          </button>
        {/each}
        {#if visibleCategories.length === 0}
          <p class="px-3 py-2 text-xs text-neutral-500">{locale.t('settings.search_no_results')}</p>
        {/if}
      </nav>
    </aside>
    {/if}

    <div class="flex-1 min-w-0 flex flex-col overflow-hidden">
      {#if mobileFriendly}
      <div class="shrink-0 flex gap-1.5 overflow-x-auto border-b border-neutral-800 bg-neutral-900 px-3 py-2">
        {#each visibleCategories as cat (cat.key)}
          <button
            type="button"
            onclick={() => selectCategory(cat.key)}
            aria-current={activeCategory === cat.key ? 'page' : undefined}
            class="shrink-0 rounded-full px-3 py-1.5 text-xs whitespace-nowrap transition-colors {activeCategory === cat.key
              ? 'bg-indigo-600 text-white font-medium'
              : 'bg-neutral-800 text-neutral-400'}"
          >
            {locale.t(cat.labelKey)}
          </button>
        {/each}
      </div>
      {/if}

      <div
        class="flex-1 overflow-y-auto {mobileFriendly ? 'p-4' : 'p-6'}"
        bind:this={settingsScrollEl}
        onscroll={onSettingsScroll}
      >
      <div class="{mobileFriendly ? '' : 'max-w-3xl'}">
      {#if loading}
        <div class="flex flex-col items-center justify-center py-12 text-neutral-500 gap-3">
          <div class="w-6 h-6 border-2 border-indigo-500 border-t-transparent rounded-full animate-spin"></div>
          <p class="text-xs text-neutral-500">{locale.t("common.loading")}</p>
        </div>
      {:else if settingsLoadError}
        <div class="rounded-xl border border-red-800/50 bg-red-950/30 p-5 space-y-3">
          <p class="text-sm text-red-200">{locale.t("settings.load_failed")}</p>
          <p class="text-xs text-red-300/90">{settingsLoadError}</p>
          <button
            type="button"
            class="px-4 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-medium cursor-pointer"
            onclick={() => void initSettings()}
          >{locale.t("common.retry")}</button>
        </div>
      {:else if config}
        {#if visibleCategories.length === 0}
          <p class="text-sm text-neutral-500">{locale.t('settings.search_no_results')}</p>
        {/if}

        <!-- Browser / App Mode Switch (admin only; hidden on mobile — users are already in browser mode) -->
        {#if isAdmin && activeCategory === "appMode" && !mobileFriendly}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="p-5 space-y-3">
            <div class="flex items-center justify-between">
              <div>
                <h3 class="text-sm font-medium text-neutral-200">
                  {config.browser_mode ? locale.t('settings.app_mode.browser_title') : locale.t('settings.app_mode.app_title')}
                </h3>
                <p class="text-xs text-neutral-500 mt-0.5">
                  {config.browser_mode
                    ? locale.t('settings.app_mode.browser_desc')
                    : locale.t('settings.app_mode.app_desc')}
                </p>
              </div>
              <button
                class="px-4 py-2 text-sm font-medium rounded-lg transition-colors {config.browser_mode
                  ? 'bg-indigo-600 hover:bg-indigo-500 text-white'
                  : 'bg-neutral-700 hover:bg-neutral-600 text-neutral-200'}"
                onclick={switchUiMode}
              >
                {config.browser_mode ? locale.t('settings.app_mode.switch_to_app') : locale.t('settings.app_mode.switch_to_browser')}
              </button>
            </div>
            {#if switchingMode}
              <p class="text-xs text-amber-400">
                {#if modeSwitchResult === "browser"}
                  {locale.t('settings.app_mode.switched_to_browser')}
                {:else if modeSwitchResult === "app"}
                  {locale.t('settings.app_mode.switched_to_app')}
                {:else}
                  {locale.t('settings.app_mode.switching_to_browser')}
                {/if}
              </p>
            {/if}
              <div class="flex items-center justify-between pt-2 border-t border-neutral-800">
                <div>
                  <label class="text-xs text-neutral-300 font-medium">{locale.t('settings.lan.enable')}</label>
                  <p class="text-xs text-neutral-500 mt-0.5">
                    {locale.t('settings.lan.enable_desc')}
                  </p>
                </div>
                <label class="relative inline-flex items-center cursor-pointer">
                  <input
                    type="checkbox"
                    bind:checked={config.lan_enabled}
                    onchange={() => { checkRestartNeeded(); void autoSave().then(loadLanInfo).then(onLanToggled); }}
                    class="sr-only peer"
                  />
                  <div class="w-9 h-5 bg-neutral-700 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-0.5 after:left-0.5 after:bg-white after:border-neutral-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-indigo-600"></div>
                </label>
              </div>
              {#if config.browser_mode}
              <div class="flex items-center justify-between pt-2 border-t border-neutral-800">
                <div>
                  <label class="text-xs text-neutral-300 font-medium">{locale.t('settings.browser_shutdown.enable')}</label>
                  <p class="text-xs text-neutral-500 mt-0.5">
                    {locale.t('settings.browser_shutdown.enable_desc')}
                  </p>
                </div>
                <label class="relative inline-flex items-center cursor-pointer">
                  <input
                    type="checkbox"
                    bind:checked={config.browser_auto_shutdown}
                    onchange={() => autoSave()}
                    class="sr-only peer"
                  />
                  <div class="w-9 h-5 bg-neutral-700 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-0.5 after:left-0.5 after:bg-white after:border-neutral-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-indigo-600"></div>
                </label>
              </div>
              {/if}
              {#if config.browser_mode || config.lan_enabled}
              <div class="flex items-center justify-between pt-2 border-t border-neutral-800">
                <div>
                  <label for="settings-trust-localhost" class="text-xs text-neutral-300 font-medium">{locale.t('settings.trust_localhost.enable')}</label>
                  <p class="text-xs text-neutral-500 mt-0.5">
                    {locale.t('settings.trust_localhost.enable_desc')}
                  </p>
                </div>
                <label class="relative inline-flex items-center cursor-pointer">
                  <input
                    id="settings-trust-localhost"
                    type="checkbox"
                    bind:checked={config.trust_localhost}
                    onchange={() => autoSave()}
                    class="sr-only peer"
                  />
                  <div class="w-9 h-5 bg-neutral-700 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-0.5 after:left-0.5 after:bg-white after:border-neutral-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-indigo-600"></div>
                </label>
              </div>
              {/if}
              {#if config.lan_enabled}
                <div class="space-y-3 pt-2 border-t border-neutral-800">
                  <p class="text-xs text-amber-400">
                    {locale.t('settings.lan.warning')}
                  </p>

                  <!-- LAN address: the mooshieui.local name first, then the IPs as a fallback -->
                  <div class="bg-neutral-800 rounded-lg px-3 py-2 space-y-1">
                    <p class="text-xs text-neutral-400">{locale.t('settings.lan.access_at')}</p>
                    {#each lanHostnameUrl ? [lanHostnameUrl, ...lanAddresses] : lanAddresses as addr (addr)}
                      <div class="flex items-center gap-2 min-w-0">
                        <span class="text-sm text-indigo-400 font-mono select-all truncate">{addr}</span>
                        <button
                          class="ml-auto shrink-0 px-2 py-0.5 text-[10px] rounded bg-neutral-700 hover:bg-neutral-600 text-neutral-200 transition-colors"
                          onclick={() => copyLanUrl(addr)}
                        >{copiedLanUrl === addr ? locale.t('common.copied') : locale.t('common.copy')}</button>
                      </div>
                    {:else}
                      <p class="text-xs text-neutral-500">{locale.t('settings.lan.no_address')}</p>
                    {/each}
                    {#if lanHostnameUrl && lanAddresses.length > 0}
                      <p class="text-[10px] text-neutral-500">{locale.t('settings.lan.hostname_hint')}</p>
                    {/if}
                    {#if !lanListening}
                      <p class="text-[10px] text-amber-400">{locale.t('settings.lan.restart_to_share')}</p>
                    {/if}
                  </div>

                  <!-- Windows Firewall: the usual reason other devices can't connect -->
                  {#if lanFirewall && lanFirewall.state !== "unsupported"}
                    <div class="bg-neutral-800 rounded-lg px-3 py-2 space-y-1">
                      <div class="flex items-center gap-2 min-w-0">
                        <p class="text-xs {lanFirewall.state === 'allowed' ? 'text-green-400' : 'text-amber-400'}">{locale.t(lanFirewallStateKeys[lanFirewall.state])}</p>
                        {#if lanFirewall.can_fix && lanFirewall.state !== "allowed"}
                          <button
                            class="ml-auto shrink-0 px-2 py-0.5 text-[10px] rounded bg-indigo-600 hover:bg-indigo-500 text-white transition-colors disabled:opacity-50"
                            disabled={lanFirewallBusy}
                            onclick={allowLanFirewall}
                          >{lanFirewallBusy ? locale.t('settings.lan.firewall_waiting') : locale.t('settings.lan.firewall_allow')}</button>
                        {/if}
                      </div>
                      {#if lanFirewall.state !== "allowed"}
                        <p class="text-[10px] text-neutral-500">{locale.t(lanFirewall.can_fix ? 'settings.lan.firewall_allow_hint' : 'settings.lan.firewall_remote')}</p>
                      {/if}
                      {#if lanFirewall.public_network}
                        <p class="text-[10px] text-amber-400">{locale.t('settings.lan.firewall_public_network')}</p>
                      {/if}
                      {#if lanFirewallError}
                        <p class="text-[10px] text-red-400">{lanFirewallError}</p>
                      {/if}
                    </div>
                  {/if}

                  <!-- Router forwarding (UPnP): opt-in access from outside the home network -->
                  <div class="bg-neutral-800 rounded-lg px-3 py-2 space-y-1">
                    <div class="flex items-center justify-between gap-2">
                      <div>
                        <label for="settings-upnp" class="text-xs text-neutral-300 font-medium">{locale.t('settings.lan.upnp_enable')}</label>
                        <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.lan.upnp_enable_desc')}</p>
                      </div>
                      <label class="relative inline-flex items-center cursor-pointer shrink-0">
                        <input
                          id="settings-upnp"
                          type="checkbox"
                          bind:checked={config.upnp_enabled}
                          onchange={() => void onUpnpToggled()}
                          class="sr-only peer"
                        />
                        <div class="w-9 h-5 bg-neutral-700 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-0.5 after:left-0.5 after:bg-white after:border-neutral-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-indigo-600"></div>
                      </label>
                    </div>
                    {#if config.upnp_enabled}
                      <p class="text-[10px] text-amber-400">{locale.t('settings.lan.upnp_warning')}</p>
                      {#if lanUpnp?.state === "pending"}
                        <p class="text-[10px] text-neutral-400">{locale.t('settings.lan.upnp_pending')}</p>
                      {:else if lanUpnp?.state === "mapped"}
                        {#if lanUpnp.external_url}
                          <p class="text-[10px] text-neutral-400">{locale.t('settings.lan.upnp_mapped')}</p>
                          <div class="flex items-center gap-2 min-w-0">
                            <span class="text-sm text-indigo-400 font-mono select-all truncate">{lanUpnp.external_url}</span>
                            <button
                              class="ml-auto shrink-0 px-2 py-0.5 text-[10px] rounded bg-neutral-700 hover:bg-neutral-600 text-neutral-200 transition-colors"
                              onclick={() => copyLanUrl(lanUpnp?.external_url ?? "")}
                            >{copiedLanUrl === lanUpnp.external_url ? locale.t('common.copied') : locale.t('common.copy')}</button>
                          </div>
                        {:else}
                          <p class="text-[10px] text-neutral-400">{locale.t('settings.lan.upnp_mapped_no_ip')}</p>
                        {/if}
                      {:else if lanUpnp?.state === "failed" && lanUpnp.error}
                        <p class="text-[10px] text-red-400">{locale.t(lanUpnpErrorKeys[lanUpnp.error])}</p>
                      {/if}
                    {/if}
                  </div>

                  <!-- Existing accounts -->
                  {#if lanAccounts.length > 0}
                    <div class="space-y-2">
                      <div class="flex items-center justify-between">
                        <p class="text-xs text-neutral-400 font-medium">{locale.t('settings.lan.accounts')}</p>
                        <p class="text-[10px] text-neutral-500">{locale.t('settings.lan.accounts_count', { shown: sortedAccounts.length, total: lanAccounts.length })}</p>
                      </div>

                      <!-- Search -->
                      <input
                        type="text"
                        placeholder={locale.t('settings.lan.search_accounts')}
                        bind:value={accountSearch}
                        class="w-full px-3 py-1.5 rounded-lg bg-neutral-800 border border-neutral-700 text-xs text-neutral-200 placeholder-neutral-500 focus:outline-none focus:border-indigo-500"
                      />

                      <!-- Sort buttons -->
                      <div class="flex gap-1">
                        {#each [["name", "settings.lan.sort_name"], ["joined", "settings.lan.sort_joined"], ["last_online", "settings.lan.sort_last_online"]] as [key, labelKey]}
                          <button
                            class="text-[10px] px-2 py-1 rounded cursor-pointer transition-colors {accountSort === key ? 'bg-indigo-600/30 text-indigo-300' : 'bg-neutral-800 text-neutral-400 hover:text-neutral-300'}"
                            onclick={() => { if (accountSort === key) { accountSortAsc = !accountSortAsc; } else { accountSort = key as typeof accountSort; accountSortAsc = true; } }}
                          >{locale.t(labelKey)} {accountSort === key ? (accountSortAsc ? '↑' : '↓') : ''}</button>
                        {/each}
                      </div>

                      <!-- Scrollable account list (max 6 visible) -->
                      <div class="max-h-72 overflow-y-auto space-y-1 pr-1">
                        {#each sortedAccounts as account}
                          <div class="flex items-center justify-between bg-neutral-800 rounded-lg px-3 py-2">
                            <div class="flex items-center gap-2 min-w-0">
                              <span class="inline-block w-2 h-2 rounded-full shrink-0 {account.online ? 'bg-green-500' : 'bg-neutral-600'}"></span>
                              <span class="text-sm text-neutral-200 truncate" title={account.username}>{account.username}</span>
                              {#if account.role === "moderator"}
                                <span class="text-[10px] px-1.5 py-0.5 rounded bg-indigo-600/30 text-indigo-300 font-medium shrink-0">{locale.t('common.role_mod')}</span>
                              {/if}
                              {#if account.role === "admin"}
                                <span class="text-[10px] px-1.5 py-0.5 rounded bg-amber-600/30 text-amber-300 font-medium shrink-0">{locale.t('common.role_admin')}</span>
                              {/if}
                              <span class="text-[10px] text-neutral-500 shrink-0">{locale.formatBytes(account.storage_limit_bytes)}</span>
                              <span class="text-[10px] text-neutral-500 shrink-0" title={account.created_at ? locale.t('settings.lan.joined_title', { date: new Date(account.created_at).toLocaleDateString() }) : ''}>
                                {account.created_at ? relativeTime(account.created_at) : ''}
                              </span>
                              {#if !account.online && account.last_online}
                                <span class="text-[10px] text-neutral-600 shrink-0" title={locale.t('settings.lan.last_online_title', { date: locale.formatDateTime(account.last_online) })}>
                                  · {relativeTime(account.last_online)}
                                </span>
                              {/if}
                            </div>
                            <button
                              class="shrink-0 ml-2 p-1 rounded hover:bg-neutral-700 text-neutral-400 hover:text-neutral-200 transition-colors cursor-pointer"
                              title={locale.t('settings.lan.manage_user', { user: account.username })}
                              onclick={() => { actionsTargetAccount = account; showAccountActionsModal = true; }}
                            >
                              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 20 20" fill="currentColor"><path fill-rule="evenodd" d="M11.49 3.17c-.38-1.56-2.6-1.56-2.98 0a1.532 1.532 0 01-2.286.948c-1.372-.836-2.942.734-2.106 2.106.54.886.061 2.042-.947 2.287-1.561.379-1.561 2.6 0 2.978a1.532 1.532 0 01.947 2.287c-.836 1.372.734 2.942 2.106 2.106a1.532 1.532 0 012.287.947c.379 1.561 2.6 1.561 2.978 0a1.533 1.533 0 012.287-.947c1.372.836 2.942-.734 2.106-2.106a1.533 1.533 0 01.947-2.287c1.561-.379 1.561-2.6 0-2.978a1.532 1.532 0 01-.947-2.287c.836-1.372-.734-2.942-2.106-2.106a1.532 1.532 0 01-2.287-.947zM10 13a3 3 0 100-6 3 3 0 000 6z" clip-rule="evenodd"/></svg>
                            </button>
                          </div>
                        {/each}
                      </div>
                    </div>
                  {:else}
                    <p class="text-xs text-neutral-500">{locale.t('settings.lan.no_accounts')}</p>
                  {/if}

                  <!-- Add account button -->
                  <button
                    class="w-full px-3 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer {lanAuthBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
                    disabled={lanAuthBusy}
                    onclick={() => { lanNewUser = ''; lanNewPass = ''; lanAuthError = null; showAddAccountModal = true; }}
                  >{locale.t('settings.lan.add_account')}</button>
                </div>
              {/if}
          </div>
        </section>
        {/if}

        <!-- Account Management (moderator in browser mode — admins see this inside the LAN section above) -->
        {#if activeCategory === "account" && canManageServer && !isAdmin && isBrowserMode}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="p-5 space-y-3">
            <h3 class="text-sm font-medium text-neutral-200">{locale.t('settings.lan.account_management')}</h3>
            <p class="text-xs text-neutral-500">{locale.t('settings.lan.account_management_desc')}</p>

            {#if lanAccounts.length > 0}
              <div class="space-y-2">
                <div class="flex items-center justify-between">
                  <p class="text-xs text-neutral-400 font-medium">{locale.t('settings.lan.accounts')}</p>
                  <p class="text-[10px] text-neutral-500">{locale.t('settings.lan.accounts_count', { shown: sortedAccounts.length, total: lanAccounts.length })}</p>
                </div>

                <input
                  type="text"
                  placeholder={locale.t('settings.lan.search_accounts')}
                  bind:value={accountSearch}
                  class="w-full px-3 py-1.5 rounded-lg bg-neutral-800 border border-neutral-700 text-xs text-neutral-200 placeholder-neutral-500 focus:outline-none focus:border-indigo-500"
                />

                <div class="flex gap-1">
                  {#each [["name", "settings.lan.sort_name"], ["joined", "settings.lan.sort_joined"], ["last_online", "settings.lan.sort_last_online"]] as [key, labelKey]}
                    <button
                      class="text-[10px] px-2 py-1 rounded cursor-pointer transition-colors {accountSort === key ? 'bg-indigo-600/30 text-indigo-300' : 'bg-neutral-800 text-neutral-400 hover:text-neutral-300'}"
                      onclick={() => { if (accountSort === key) { accountSortAsc = !accountSortAsc; } else { accountSort = key as typeof accountSort; accountSortAsc = true; } }}
                    >{locale.t(labelKey)} {accountSort === key ? (accountSortAsc ? '↑' : '↓') : ''}</button>
                  {/each}
                </div>

                <div class="max-h-72 overflow-y-auto space-y-1 pr-1">
                  {#each sortedAccounts as account}
                    <div class="flex items-center justify-between bg-neutral-800 rounded-lg px-3 py-2">
                      <div class="flex items-center gap-2 min-w-0">
                        <span class="inline-block w-2 h-2 rounded-full shrink-0 {account.online ? 'bg-green-500' : 'bg-neutral-600'}"></span>
                        <span class="text-sm text-neutral-200 truncate" title={account.username}>{account.username}</span>
                        {#if account.role === "moderator"}
                          <span class="text-[10px] px-1.5 py-0.5 rounded bg-indigo-600/30 text-indigo-300 font-medium shrink-0">{locale.t('common.role_mod')}</span>
                        {/if}
                        {#if account.role === "admin"}
                          <span class="text-[10px] px-1.5 py-0.5 rounded bg-amber-600/30 text-amber-300 font-medium shrink-0">{locale.t('common.role_admin')}</span>
                        {/if}
                        {#if account.role === "user"}
                          <span class="text-[10px] text-neutral-500 shrink-0">{locale.formatBytes(account.storage_limit_bytes)}</span>
                        {/if}
                        <span class="text-[10px] text-neutral-500 shrink-0" title={account.created_at ? locale.t('settings.lan.joined_title', { date: new Date(account.created_at).toLocaleDateString() }) : ''}>
                          {account.created_at ? relativeTime(account.created_at) : ''}
                        </span>
                        {#if !account.online && account.last_online}
                          <span class="text-[10px] text-neutral-600 shrink-0" title={locale.t('settings.lan.last_online_title', { date: locale.formatDateTime(account.last_online) })}>
                            · {relativeTime(account.last_online)}
                          </span>
                        {/if}
                      </div>
                      {#if account.role === "user"}
                        <button
                          class="shrink-0 ml-2 p-1 rounded hover:bg-neutral-700 text-neutral-400 hover:text-neutral-200 transition-colors cursor-pointer"
                          title={locale.t('settings.lan.manage_user', { user: account.username })}
                          onclick={() => { actionsTargetAccount = account; showAccountActionsModal = true; }}
                        >
                          <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 20 20" fill="currentColor"><path fill-rule="evenodd" d="M11.49 3.17c-.38-1.56-2.6-1.56-2.98 0a1.532 1.532 0 01-2.286.948c-1.372-.836-2.942.734-2.106 2.106.54.886.061 2.042-.947 2.287-1.561.379-1.561 2.6 0 2.978a1.532 1.532 0 01.947 2.287c-.836 1.372.734 2.942 2.106 2.106a1.532 1.532 0 012.287.947c.379 1.561 2.6 1.561 2.978 0a1.533 1.533 0 012.287-.947c1.372.836 2.942-.734 2.106-2.106a1.533 1.533 0 01.947-2.287c1.561-.379 1.561-2.6 0-2.978a1.532 1.532 0 01-.947-2.287c.836-1.372-.734-2.942-2.106-2.106a1.532 1.532 0 01-2.287-.947zM10 13a3 3 0 100-6 3 3 0 000 6z" clip-rule="evenodd"/></svg>
                        </button>
                      {/if}
                    </div>
                  {/each}
                </div>
              </div>
            {:else}
              <p class="text-xs text-neutral-500">{locale.t('settings.lan.no_accounts_found')}</p>
            {/if}

            <!-- Add account button (moderators can create accounts too) -->
            <button
              class="w-full px-3 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer {lanAuthBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
              disabled={lanAuthBusy}
              onclick={() => { lanNewUser = ''; lanNewPass = ''; lanAuthError = null; showAddAccountModal = true; }}
            >{locale.t('settings.lan.add_account')}</button>

            {#if lanAuthError}
              <p class="text-xs text-red-400 mt-1">{lanAuthError}</p>
            {/if}
          </div>
        </section>
        {/if}

        <!-- Queue (all users — always shown when section visible) -->
        {#if activeCategory === "queue"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.queue.title')}
          </div>
          <div class="px-5 pb-5 space-y-3">
            {#if queueData === null}
              <p class="text-xs text-neutral-500">{locale.t('settings.queue.loading')}</p>
            {:else}
              {@const rIds = runningIds(queueData)}
              {@const positions = queueData.queue_positions ?? []}
              {#if positions.length === 0}
                <p class="text-xs text-neutral-500">{locale.t('settings.queue.empty')}</p>
              {:else}
                <div class="space-y-1.5">
                  {#each positions as entry (entry.prompt_id)}
                    {@const isRunning = rIds.has(entry.prompt_id)}
                    <div class="flex items-center gap-2 rounded-lg px-3 py-2 text-xs
                      {isRunning ? 'bg-indigo-900/40 border border-indigo-700/50' : 'bg-neutral-800'}">
                      <span class="w-5 text-center font-bold shrink-0
                        {isRunning ? 'text-indigo-300' : 'text-neutral-400'}">
                        {isRunning ? '▶' : `#${entry.position + 1}`}
                      </span>
                      <span class="flex-1 font-mono text-neutral-300 truncate" title={entry.prompt_id}>
                        {entry.prompt_id.slice(0, 20)}{entry.prompt_id.length > 20 ? '…' : ''}
                      </span>
                      {#if canManageServer}
                        <span class="shrink-0 text-neutral-400 italic">
                          {entry.username ?? 'admin'}
                        </span>
                      {/if}
                      <span class="shrink-0 rounded-full px-1.5 py-0.5 text-[10px] font-medium
                        {isRunning ? 'bg-indigo-600 text-white' : 'bg-neutral-700 text-neutral-400'}">
                        {isRunning ? locale.t('settings.queue.status_running') : locale.t('settings.queue.status_pending')}
                      </span>
                    </div>
                  {/each}
                </div>
              {/if}
              <p class="text-[10px] text-neutral-600">{locale.t('settings.queue.auto_refresh')}</p>

              {#if canManageServer}
                <div class="pt-2 border-t border-neutral-800 space-y-2">
                  {#if clearQueueError}
                    <p class="text-xs text-red-400">{clearQueueError}</p>
                  {/if}
                  {#if clearQueueDone}
                    <p class="text-xs text-green-400">{locale.t('settings.queue.cleared')}</p>
                  {/if}
                  {#if showClearQueueConfirm}
                    <p class="text-xs text-amber-300">{locale.t('settings.queue.clear_confirm')}</p>
                    <div class="flex gap-2">
                      <button
                        class="flex-1 py-2 rounded-lg text-xs font-medium bg-neutral-700 hover:bg-neutral-600 text-neutral-300 transition-colors cursor-pointer"
                        onclick={() => (showClearQueueConfirm = false)}
                      >{locale.t('common.cancel')}</button>
                      <button
                        class="flex-1 py-2 rounded-lg text-xs font-medium bg-red-600 hover:bg-red-500 text-white transition-colors cursor-pointer disabled:opacity-50"
                        disabled={clearQueueBusy}
                        onclick={handleClearQueue}
                      >{clearQueueBusy ? locale.t('settings.queue.clearing') : locale.t('settings.queue.clear_confirm_yes')}</button>
                    </div>
                  {:else}
                    <button
                      class="w-full py-2 rounded-lg text-xs font-medium bg-red-600/20 hover:bg-red-600/40 text-red-300 border border-red-800/50 transition-colors cursor-pointer"
                      onclick={() => { clearQueueError = null; showClearQueueConfirm = true; }}
                    >{locale.t('settings.queue.clear_button')}</button>
                  {/if}
                </div>
              {/if}
            {/if}
          </div>
        </section>
        {/if}

        <!-- Connection (admin / moderator) -->
        {#if isAdmin && activeCategory === "connection"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.connection.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">
          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.connection.server_mode')}<span class="text-amber-400">*</span></label>
            <select
              bind:value={config.server_mode}
              onchange={() => { autoSave(); }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="autolaunch">{locale.t('settings.connection.mode_autolaunch')}</option>
              <option value="remote">{locale.t('settings.connection.mode_remote')}</option>
            </select>
          </div>

          {#if config.server_mode === "remote"}
          <p class="text-xs text-neutral-500">{locale.t('settings.connection.mode_remote_desc')}</p>
          {/if}

          {#if config.server_mode === "autolaunch"}
          <div class="flex items-center justify-between">
            <div>
              <p class="text-sm text-neutral-200">{locale.t('settings.connection.auto_start')}</p>
              <p class="text-xs text-neutral-500">{locale.t('settings.connection.auto_start_desc')}</p>
            </div>
            <button
              class="w-10 h-5 rounded-full transition-colors cursor-pointer {config.auto_start !== false ? 'bg-indigo-600' : 'bg-neutral-700'}"
              onclick={() => { config!.auto_start = config!.auto_start === false; autoSave(); }}
              role="switch"
              aria-checked={config.auto_start !== false}
            >
              <div class="w-4 h-4 rounded-full bg-white shadow transition-transform {config.auto_start !== false ? 'translate-x-5' : 'translate-x-0.5'}"></div>
            </button>
          </div>
          <div class="flex items-center justify-between gap-4">
            <div>
              <p class="text-sm text-neutral-200">{locale.t('settings.connection.idle_unload')}</p>
              <p class="text-xs text-neutral-500">{locale.t('settings.connection.idle_unload_desc')}</p>
            </div>
            <button
              class="w-10 h-5 shrink-0 rounded-full transition-colors cursor-pointer {config.comfyui_idle_unload ? 'bg-indigo-600' : 'bg-neutral-700'}"
              onclick={() => { config!.comfyui_idle_unload = !config!.comfyui_idle_unload; autoSave(); }}
              role="switch"
              aria-checked={config.comfyui_idle_unload}
              aria-label={locale.t('settings.connection.idle_unload')}
            >
              <div class="w-4 h-4 rounded-full bg-white shadow transition-transform {config.comfyui_idle_unload ? 'translate-x-5' : 'translate-x-0.5'}"></div>
            </button>
          </div>
          {#if config.comfyui_idle_unload}
          <div class="flex items-center justify-between gap-4 pl-4">
            <label for="comfyui-idle-unload-minutes" class="text-xs text-neutral-400">{locale.t('settings.connection.idle_unload_after')}</label>
            <select
              id="comfyui-idle-unload-minutes"
              bind:value={config.comfyui_idle_unload_minutes}
              onchange={() => { autoSave(); }}
              class="shrink-0 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              {#each [5, 10, 15, 30, 60] as minutes (minutes)}
                <option value={minutes}>{locale.t('settings.connection.idle_unload_minutes', { minutes })}</option>
              {/each}
            </select>
          </div>
          {/if}
          {/if}

          <div class="grid grid-cols-3 gap-3">
            <div class="col-span-2">
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.connection.server_url')}<span class="text-amber-400">*</span></label>
              <input
                type="text"
                bind:value={config.server_url}
                oninput={checkRestartNeeded}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                placeholder={locale.t('settings.connection.server_url_placeholder')}
              />
              {#if config.server_mode === "remote"}
              <p class="text-xs text-neutral-500 mt-1">{locale.t('settings.connection.remote_url_hint')}</p>
              {/if}
            </div>
            <div>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.connection.port')}<span class="text-amber-400">*</span></label>
              <input
                type="number"
                bind:value={config.server_port}
                oninput={checkRestartNeeded}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
                min="1"
                max="65535"
              />
            </div>
            <div class={mobileFriendly ? "col-span-3" : ""}>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.connection.network_proxy')}</label>
              <input
                type="text"
                bind:value={config.network_proxy}
                oninput={checkRestartNeeded}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                placeholder={locale.t('settings.connection.proxy_placeholder')}
              />
              <p class="text-xs text-neutral-500 mt-1">{locale.t('settings.connection.network_proxy_desc')}</p>
            </div>
            <div class={mobileFriendly ? "col-span-3" : ""}>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.connection.pip_index_url')}</label>
              <input
                type="text"
                bind:value={config.pip_index_url}
                oninput={checkRestartNeeded}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                placeholder={locale.t('settings.connection.pip_index_placeholder')}
              />
              <p class="text-xs text-neutral-500 mt-1">{locale.t('settings.connection.pip_index_url_desc')}</p>
            </div>
            <div class="col-span-3">
              <label class="block text-xs text-neutral-400 mb-1">{locale.t("settings.connection.output_filename_template")}</label>
              <input
                type="text"
                bind:value={config.output_filename_template}
                oninput={checkRestartNeeded}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                placeholder={`{prompt_id}__{mode}__{model}__{seed}`}
              />
              <p class="text-xs text-neutral-500 mt-1">
                {locale.t("settings.connection.output_filename_keys", {
                  prompt_id: "{prompt_id}",
                  mode: "{mode}",
                  index: "{index}",
                  date: "{date}",
                  time: "{time}",
                  model: "{model}",
                  seed: "{seed}",
                })}
              </p>
            </div>
            <div class="col-span-3">
              <label class="block text-xs text-neutral-400 mb-1">{locale.t("settings.connection.webhook_url")}</label>
              <input
                type="text"
                bind:value={config.webhook_url}
                oninput={checkRestartNeeded}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                placeholder={locale.t("settings.connection.webhook_url_placeholder")}
              />
              <div class="mt-2 flex flex-wrap gap-4 text-xs text-neutral-400">
                <label class="inline-flex items-center gap-2">
                  <input type="checkbox" bind:checked={config.webhook_include_sensitive} class="accent-indigo-500" />
                  {locale.t("settings.connection.webhook_include_sensitive")}
                </label>
                <label class="inline-flex items-center gap-2">
                  <input type="checkbox" bind:checked={config.webhook_allow_private_targets} class="accent-indigo-500" />
                  {locale.t("settings.connection.webhook_allow_private")}
                </label>
              </div>
              <p class="text-xs text-neutral-500 mt-1">{locale.t("settings.connection.webhook_events")}</p>
            </div>
            <div class="col-span-3 border-t border-neutral-800 pt-4">
              <label class="inline-flex items-center gap-2 text-sm text-neutral-200">
                <input type="checkbox" bind:checked={config.eagle_enabled} class="accent-indigo-500" />
                {locale.t("settings.connection.eagle_enabled")}
              </label>
              <p class="text-xs text-neutral-500 mt-1">{locale.t("settings.connection.eagle_hint")}</p>
              <label class="mt-2 inline-flex items-center gap-2 text-xs text-neutral-400">
                <input type="checkbox" bind:checked={config.eagle_auto_send} disabled={!config.eagle_enabled} class="accent-indigo-500" />
                {locale.t("settings.connection.eagle_auto_send")}
              </label>
              <div class="mt-2 flex flex-wrap items-end gap-2">
                <div class="flex-1 min-w-48">
                  <label class="block text-xs text-neutral-400 mb-1" for="eagle-folder-id">{locale.t("settings.connection.eagle_folder_id")}</label>
                  <input
                    id="eagle-folder-id"
                    type="text"
                    bind:value={config.eagle_folder_id}
                    class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                    placeholder={locale.t("settings.connection.eagle_folder_placeholder")}
                  />
                </div>
                <button
                  type="button"
                  onclick={testEagle}
                  disabled={eagleChecking}
                  class="px-3 py-2 rounded-lg text-sm bg-neutral-800 border border-neutral-700 text-neutral-200 hover:bg-neutral-700 disabled:opacity-50 transition-colors"
                >{locale.t("settings.connection.eagle_test")}</button>
              </div>
              {#if eagleCheck}
                <p class="text-xs mt-1 {eagleCheck.ok ? 'text-emerald-400' : 'text-amber-400'}">{eagleCheck.text}</p>
              {/if}
            </div>
          </div>
          </div>
        </section>
        {/if}

        <!-- Appearance -->
        {#if activeCategory === "appearance"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.appearance.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">
          {#if deviceSupportsMobileLayout}
            <div class="rounded-lg border border-neutral-700 bg-neutral-950/60 p-4">
              <div class="flex items-center justify-between gap-3">
                <div>
                  <p class="text-xs font-medium text-neutral-200">{locale.t('settings.appearance.layout_title')}</p>
                  <p class="text-[10px] text-neutral-500 mt-1">{locale.t('settings.appearance.layout_desc')}</p>
                </div>
                <button
                  type="button"
                  class="shrink-0 px-3 py-2 text-xs font-medium rounded-lg bg-neutral-800 border border-neutral-700 text-neutral-100 hover:bg-neutral-700 transition-colors cursor-pointer"
                  onclick={switchLayout}
                >
                  {useMobileLayout ? locale.t('settings.appearance.layout_use_desktop') : locale.t('settings.appearance.layout_use_mobile')}
                </button>
              </div>
            </div>
          {/if}
          <p class="text-xs font-medium text-neutral-300">{locale.t("settings.appearance.builtin_theme")}</p>
          <p class="text-[10px] text-neutral-500 -mt-2">{locale.t("settings.appearance.builtin_palette_hint")}</p>
          <div class="grid grid-cols-2 gap-3">
            <div>
              <label for="theme-mode" class="block text-xs text-neutral-400 mb-1">{locale.t('settings.appearance.theme')}</label>
              <select
                id="theme-mode"
                name="theme-mode"
                bind:value={config.theme}
                onchange={() => { if (config) { applyTheme(config); autoSave(); } }}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
              >
                <option value="dark">{locale.t('settings.appearance.theme_dark')}</option>
                <option value="light">{locale.t('settings.appearance.theme_light')}</option>
              </select>
            </div>

            <div>
              <label for="theme-palette" class="block text-xs text-neutral-400 mb-1">{locale.t('settings.appearance.palette')}</label>
              <select
                id="theme-palette"
                name="theme-palette"
                bind:value={config.theme_palette}
                onchange={() => { if (config) { config.theme_profile_id = null; applyTheme(config); autoSave(); } }}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
              >
                {#each THEME_PALETTES as palette}
                  <option value={palette.value}>{palette.label}</option>
                {/each}
              </select>
            </div>

            <div>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                {locale.t('settings.appearance.font_scale')}
                <span class="text-neutral-300">{Math.round(config.font_scale * 100)}%</span>
              </label>
              <input
                type="range"
                bind:value={config.font_scale}
                onchange={() => { autoSave(); }}
                oninput={() => { if (config) applyFontScale(config.font_scale); }}
                min="0.75"
                max="1.5"
                step="0.05"
                class="w-full accent-indigo-500"
              />
            </div>
          </div>

          {#if config.theme_profile_id}
            <p class="text-[10px] text-amber-400/90">{locale.t("settings.appearance.custom_theme_active_hint")}</p>
          {/if}

          <div class="rounded-lg border border-indigo-500/30 bg-neutral-950/80 p-4 space-y-3">
            <div>
              <h3 class="text-sm font-medium text-neutral-100">{locale.t("settings.appearance.custom_themes_title")}</h3>
              <p class="text-[10px] text-neutral-500 mt-1">{locale.t("settings.appearance.custom_themes_desc")}</p>
            </div>

            {#if (config.theme_profiles ?? []).length === 0}
              <p class="text-xs text-neutral-400">{locale.t("settings.appearance.no_custom_themes")}</p>
            {/if}

            <div class="flex flex-col sm:flex-row items-stretch sm:items-end gap-2">
              <div class="flex-1 min-w-0">
                <label for="custom-theme-name" class="block text-xs text-neutral-400 mb-1">{locale.t("settings.appearance.custom_theme_name")}</label>
                <input
                  id="custom-theme-name"
                  type="text"
                  bind:value={newThemeName}
                  class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100"
                  placeholder={locale.t("settings.appearance.custom_theme_name_placeholder")}
                  onkeydown={(e) => { if (e.key === "Enter") openThemeCreatorModal(); }}
                />
              </div>
              <button
                type="button"
                class="shrink-0 px-4 py-2 text-sm font-medium rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white transition-colors cursor-pointer"
                onclick={openThemeCreatorModal}
              >{locale.t("settings.appearance.create_theme")}</button>
            </div>

            <div>
              <label for="saved-theme-select" class="block text-xs text-neutral-400 mb-1">{locale.t("settings.appearance.saved_themes")}</label>
              <select
                id="saved-theme-select"
                value={config.theme_profile_id ?? "__builtin__"}
                onchange={(event) => {
                  if (!config) return;
                  const value = (event.target as HTMLSelectElement).value;
                  config.theme_profile_id = value === "__builtin__" ? null : value;
                  applyTheme(config);
                  autoSave();
                }}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100"
              >
                <option value="__builtin__">{locale.t("settings.appearance.use_builtin_palette")}</option>
                {#each config.theme_profiles ?? [] as profile}
                  <option value={profile.id}>{profile.name}</option>
                {/each}
              </select>
            </div>

            {#if activeThemeProfile}
              <div class="rounded-lg border border-neutral-800 bg-neutral-900/70 p-2 space-y-2">
                <div class="text-xs text-neutral-300 font-medium">{locale.t("settings.appearance.theme_preview")}</div>
                <div class="grid grid-cols-2 gap-2">
                  <div class="rounded-md border border-neutral-700 p-2 space-y-1" style="background:{activeThemeProfile.dark.background}; color:{activeThemeProfile.dark.text}">
                    <div class="text-[10px] font-semibold">{locale.t("settings.appearance.dark_preview")}</div>
                    <div class="h-2 rounded" style="background:{activeThemeProfile.dark.main}"></div>
                    <div class="h-2 rounded" style="background:{activeThemeProfile.dark.sub}"></div>
                    <div class="h-2 rounded" style="background:{activeThemeProfile.dark.trim}"></div>
                  </div>
                  <div class="rounded-md border border-neutral-700 p-2 space-y-1" style="background:{activeThemeProfile.light.background}; color:{activeThemeProfile.light.text}">
                    <div class="text-[10px] font-semibold">{locale.t("settings.appearance.light_preview")}</div>
                    <div class="h-2 rounded" style="background:{activeThemeProfile.light.main}"></div>
                    <div class="h-2 rounded" style="background:{activeThemeProfile.light.sub}"></div>
                    <div class="h-2 rounded" style="background:{activeThemeProfile.light.trim}"></div>
                  </div>
                </div>
                <div class="flex items-center gap-2 text-[10px] text-neutral-400">
                  <span>{locale.t("settings.appearance.logo_preview")}</span>
                  {#if activeThemeProfile.logo_image}
                    <img src={activeThemeProfile.logo_image} alt={locale.t("settings.appearance.logo_preview_alt")} class="w-6 h-6 rounded object-cover border border-neutral-700" />
                  {:else}
                    <span class="text-neutral-500">-</span>
                  {/if}
                  <span class="ml-2">{locale.t("settings.appearance.background_preview")}</span>
                  {#if activeThemeProfile.background_image}
                    <span class="text-green-400">{locale.t("settings.appearance.status_on")}</span>
                  {:else}
                    <span class="text-neutral-500">{locale.t("settings.appearance.status_off")}</span>
                  {/if}
                </div>
              </div>

              <div class="flex flex-wrap gap-2">
                <button
                  type="button"
                  class="px-3 py-1.5 text-xs rounded bg-indigo-600 hover:bg-indigo-500 text-white transition-colors cursor-pointer"
                  onclick={openThemeEditorModal}
                >{locale.t("settings.appearance.edit_theme")}</button>
                <button
                  type="button"
                  class="px-3 py-1.5 text-xs rounded bg-red-700/70 hover:bg-red-700 text-white transition-colors cursor-pointer"
                  onclick={removeActiveThemeProfile}
                >{locale.t("settings.appearance.delete_theme_profile")}</button>
              </div>
            {/if}

            <div class="flex gap-2">
              <button class="px-3 py-1.5 text-xs rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-100 transition-colors cursor-pointer" onclick={exportThemeProfiles}>
                {locale.t("settings.appearance.export_themes")}
              </button>
              <label class="px-3 py-1.5 text-xs rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-100 transition-colors cursor-pointer">
                {locale.t("settings.appearance.import_themes")}
                <input type="file" accept=".json,application/json" class="hidden" onchange={importThemeProfiles} />
              </label>
            </div>
            {#if themeImportError}<p class="text-xs text-red-400">{themeImportError}</p>{/if}
            {#if themeImportDone}<p class="text-xs text-green-400">{locale.t("settings.appearance.themes_imported")}</p>{/if}
            {#if themeExportError}<p class="text-xs text-red-400">{themeExportError}</p>{/if}
            {#if themeExportDone}<p class="text-xs text-green-400">{locale.t("settings.appearance.themes_exported")}</p>{/if}
          </div>

          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.appearance.color_vision')}</label>
            <select
              bind:value={accessibility.visionSimulatorMode}
              onchange={() => accessibility.saveSettings()}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="none">{locale.t('settings.appearance.sim_none')}</option>
              <option value="protanopia">{locale.t('settings.appearance.sim_protanopia')}</option>
              <option value="deuteranopia">{locale.t('settings.appearance.sim_deuteranopia')}</option>
              <option value="tritanopia">{locale.t('settings.appearance.sim_tritanopia')}</option>
            </select>
            <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.appearance.sim_note')}</p>
          </div>

          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="enable-style-presets"
              bind:checked={generation.stylePresetsEnabled}
              onchange={() => {
                generation.saveSettings();
              }}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="enable-style-presets" class="text-sm text-neutral-200">{locale.t('settings.appearance.style_presets')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.appearance.style_presets_desc')}</p>
            </div>
          </div>

          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="show-info-tips"
              bind:checked={accessibility.showInfoTips}
              onchange={() => accessibility.saveSettings()}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="show-info-tips" class="text-sm text-neutral-200">{locale.t('settings.appearance.show_info_tips_label')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.appearance.show_info_tips_tip')}</p>
            </div>
          </div>

          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="dyslexic-font"
              bind:checked={accessibility.dyslexicFont}
              onchange={() => accessibility.saveSettings()}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="dyslexic-font" class="text-sm text-neutral-200">{locale.t('settings.appearance.dyslexic_font')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.appearance.dyslexic_font_desc')}</p>
            </div>
          </div>

          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="experimental-model3d"
              checked={model3d.enabled}
              onchange={(e) => model3d.setEnabled(e.currentTarget.checked)}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="experimental-model3d" class="text-sm text-neutral-200">{locale.t('settings.appearance.experimental_3d')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.appearance.experimental_3d_desc')}</p>
            </div>
          </div>

          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="experimental-nai-multi-char-pr"
              checked={novelai.experimentalMultiCharPr}
              onchange={(e) => {
                const enabled = e.currentTarget.checked;
                novelai.setExperimentalMultiCharPr(enabled);
                if (!enabled) generation.updateNovelAiMultiCharPr({ enabled: false });
              }}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="experimental-nai-multi-char-pr" class="text-sm text-neutral-200">{locale.t('settings.appearance.experimental_nai_multi_char_pr')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.appearance.experimental_nai_multi_char_pr_desc')}</p>
            </div>
          </div>

          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.appearance.language')}</label>
            <select
              bind:value={locale.current}
              onchange={() => locale.saveSettings()}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              {#each LOCALE_OPTIONS as opt}
                <option value={opt.value}>{opt.label}</option>
              {/each}
            </select>
            <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.appearance.language_desc')}</p>
          </div>
          </div>
        </section>
        {/if}

        <!-- Performance (admin / moderator) -->
        {#if isAdmin && activeCategory === "performance"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.performance.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">
          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.performance.vram_mode')}<span class="text-amber-400">*</span></label>
            <select
              bind:value={config.vram_mode}
              onchange={() => { autoSave(); }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="high">{locale.t('settings.performance.vram_high')}</option>
              <option value="normal">{locale.t('settings.performance.vram_normal')}</option>
              <option value="low">{locale.t('settings.performance.vram_low')}</option>
              <option value="none">{locale.t('settings.performance.vram_none')}</option>
            </select>
            <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.performance.vram_note')}</p>
          </div>

          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.performance.attention_backend')}<span class="text-amber-400">*</span></label>
            <select
              value={config.attention_backend}
              onchange={(e) => { handleAttentionChange((e.target as HTMLSelectElement).value); }}
              disabled={attentionInstalling}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
            >
              <option value="default">{locale.t('settings.performance.attention_default')}</option>
              <option value="comfy_kitchen" disabled={backendBlocked('comfy_kitchen')}>{locale.t('settings.performance.attention_comfy_kitchen')}</option>
              <option value="sage_v1" disabled={backendBlocked('sage_v1')}>{locale.t('settings.performance.attention_sage_v1')}</option>
              <option value="sage_v2" disabled={backendBlocked('sage_v2')}>{locale.t('settings.performance.attention_sage_v2')}</option>
              <option value="flash_v1" disabled={backendBlocked('flash_v1')}>{locale.t('settings.performance.attention_flash_v1')}</option>
              <option value="flash_v2" disabled={backendBlocked('flash_v2')}>{locale.t('settings.performance.attention_flash_v2')}</option>
            </select>
            {#if attentionInstalling}
              <p class="text-[10px] text-indigo-400 mt-0.5 flex items-center gap-1">
                <span class="inline-block w-3 h-3 border border-indigo-400 border-t-transparent rounded-full animate-spin"></span>
                {locale.t('settings.performance.attention_installing')}
              </p>
            {:else if attentionError}
              <p class="text-[10px] text-red-400 mt-0.5">{attentionError}</p>
            {:else}
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.performance.attention_note')}</p>
            {/if}

            {#if attentionStatus && attentionStatus.compute_capability == null && attentionStatus.support.every((s) => !s.supported)}
              <p class="text-[10px] text-amber-400/80 mt-1">{locale.t('settings.performance.attention_no_gpu_backends')}</p>
            {:else if attentionStatus}
              {#each attentionStatus.support.filter((s) => !s.supported) as s (s.backend)}
                <p class="text-[10px] text-amber-400/80 mt-1">{backendLabel(s.backend)}: {backendReason(s)}</p>
              {/each}
            {/if}

            <div class="rounded-lg border border-neutral-800 bg-neutral-950/50 p-3 space-y-2 mt-2">
              <p class="text-[10px] text-neutral-500">{locale.t('settings.performance.attention_status_desc')}</p>

              <div class="space-y-1.5 text-[11px]">
                <div class="flex items-start gap-2">
                  <span class="w-32 shrink-0 text-neutral-500">{locale.t('settings.paths.venv')}</span>
                  <span class="min-w-0 break-all font-mono text-neutral-300">
                    {attentionStatusVenvPath || locale.t('common.none')}
                  </span>
                </div>

                <div class="flex items-start gap-2">
                  <span class="w-32 shrink-0 text-neutral-500">{locale.t('settings.performance.attention_installed_packages')}</span>
                  <span class="min-w-0 break-all text-neutral-200">
                    {#if attentionStatusLoading && !attentionStatus}
                      {locale.t('common.loading')}
                    {:else if attentionStatus?.venv_packages.length}
                      {attentionStatus.venv_packages.join(", ")}
                    {:else}
                      {locale.t('common.none')}
                    {/if}
                  </span>
                </div>

                <div class="flex items-start gap-2">
                  <span class="w-32 shrink-0 text-neutral-500">{locale.t('settings.performance.attention_compute_capability')}</span>
                  <span class="text-neutral-200">
                    {#if attentionStatusLoading && !attentionStatus}
                      {locale.t('common.loading')}
                    {:else if attentionStatus?.compute_capability != null}
                      {attentionStatus.compute_capability.toFixed(1)}
                    {:else}
                      {locale.t('settings.performance.attention_not_detected')}
                    {/if}
                  </span>
                </div>
              </div>

              {#if attentionStatusError}
                <p class="text-[10px] text-red-400">{attentionStatusError}</p>
              {/if}

              <p class="text-[10px] text-neutral-500">{locale.t('settings.performance.attention_install_target')}</p>
              <p class="text-[10px] text-amber-400/80">{locale.t('settings.performance.attention_external_env')}</p>
              <p class="text-[10px] text-amber-400/80">{locale.t('setup.attention.compile_warning')}</p>
            </div>
          </div>

          <div class="flex items-center gap-3">
            <input
              type="checkbox"
              id="comfy-kitchen-triton"
              bind:checked={config.comfy_kitchen_triton}
              onchange={() => { autoSave(); }}
              class="w-4 h-4 accent-indigo-500 rounded"
            />
            <label for="comfy-kitchen-triton" class="text-sm text-neutral-200 flex items-center gap-1.5">
              <span>{locale.t('settings.performance.comfy_kitchen_triton')}<span class="text-amber-400">*</span></span>
              <InfoTip text={locale.t('settings.performance.comfy_kitchen_triton_tip')} />
            </label>
          </div>

          <div>
            <label for="preview-method" class="flex items-center gap-1.5 text-xs text-neutral-400 mb-1">
              <span>{locale.t('settings.performance.preview_method')}<span class="text-amber-400">*</span></span>
              <InfoTip text={locale.t('settings.performance.preview_method_tip')} />
            </label>
            <select
              id="preview-method"
              bind:value={config.preview_method}
              onchange={() => { autoSave(); }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="auto">{locale.t('settings.performance.preview_auto')}</option>
              <option value="latent2rgb">{locale.t('settings.performance.preview_latent2rgb')}</option>
              <option value="taesd">{locale.t('settings.performance.preview_taesd')}</option>
              <option value="none">{locale.t('settings.performance.preview_none')}</option>
            </select>
          </div>

          <div>
            <label for="reserve-vram-gb" class="flex items-center gap-1.5 text-xs text-neutral-400 mb-1">
              <span>{locale.t('settings.performance.reserve_vram')}<span class="text-amber-400">*</span></span>
              <InfoTip text={locale.t('settings.performance.reserve_vram_tip')} />
            </label>
            <input
              id="reserve-vram-gb"
              type="number"
              min="0"
              max="64"
              step="0.5"
              bind:value={config.reserve_vram_gb}
              onchange={() => {
                if (!config) return;
                const parsed = Number(config.reserve_vram_gb);
                config.reserve_vram_gb = Number.isFinite(parsed) ? Math.min(64, Math.max(0, parsed)) : 0;
                autoSave();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            />
          </div>

          <div class="flex items-center gap-3">
            <input
              type="checkbox"
              id="restart-on-oom"
              bind:checked={config.restart_on_oom}
              onchange={() => { autoSave(); }}
              class="w-4 h-4 accent-indigo-500 rounded"
            />
            <label for="restart-on-oom" class="text-sm text-neutral-200 flex items-center gap-1.5">
              <span>{locale.t('settings.performance.restart_on_oom')}</span>
              <InfoTip text={locale.t('settings.performance.restart_on_oom_tip')} />
            </label>
          </div>

          {#if !isBrowserMode && comfyuiVersion}
          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.performance.comfyui_version')}</label>
            <div class="rounded-lg border border-neutral-800 bg-neutral-950/50 p-3 space-y-2">
              <div class="space-y-1.5 text-[11px]">
                <div class="flex items-start gap-2">
                  <span class="w-32 shrink-0 text-neutral-500">{locale.t('settings.performance.comfyui_installed')}</span>
                  <span class="min-w-0 break-all font-mono text-neutral-200">
                    {comfyuiVersion.installed || locale.t('settings.performance.comfyui_unknown')}
                  </span>
                </div>
                <div class="flex items-start gap-2">
                  <span class="w-32 shrink-0 text-neutral-500">{locale.t('settings.performance.comfyui_target')}</span>
                  <span class="min-w-0 break-all font-mono text-neutral-200">{comfyuiVersion.target}</span>
                </div>
              </div>

              {#if comfyuiUpdateBusy}
                <p class="text-[10px] text-indigo-400 flex items-center gap-1">
                  <span class="inline-block w-3 h-3 border border-indigo-400 border-t-transparent rounded-full animate-spin"></span>
                  {activeComfyuiProgress || locale.t('settings.performance.comfyui_updating')}
                </p>
                {#if activeComfyuiDetail}
                  <p class="truncate font-mono text-[9px] text-neutral-400" title={activeComfyuiDetail}>
                    {activeComfyuiDetail}
                  </p>
                {/if}
              {:else if activeComfyuiError}
                <p class="text-[10px] text-red-400">{activeComfyuiError}</p>
              {/if}

              {#if comfyuiVersion.update_available}
                <p class="text-[10px] text-amber-400/80">
                  {comfyuiVersion.update_incomplete
                    ? locale.t('settings.performance.comfyui_update_incomplete')
                    : locale.t('settings.performance.comfyui_update_available')}
                </p>
                <button
                  onclick={handleComfyuiUpdate}
                  disabled={comfyuiUpdateBusy}
                  class="px-3 py-1.5 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-sm transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
                >
                  {comfyuiVersion.update_incomplete
                    ? locale.t('comfyui_update.finish_action')
                    : locale.t('settings.performance.comfyui_update_button')}
                </button>
              {:else}
                <p class="text-[10px] text-neutral-500">{locale.t('settings.performance.comfyui_up_to_date')}</p>
              {/if}

              <p class="text-[10px] text-neutral-500">{locale.t('settings.performance.comfyui_update_note')}</p>

              {#if comfyuiSnapshots.length > 0}
                <div class="pt-2 mt-1 border-t border-neutral-800 space-y-1.5">
                  <span class="block text-[11px] font-medium text-neutral-300">
                    {locale.t('settings.performance.comfyui_rollback_heading')}
                  </span>
                  <div class="space-y-1.5">
                    {#each comfyuiSnapshots as snap (snap.id)}
                      <div class="flex flex-wrap items-center justify-between gap-2 px-2.5 py-1.5 rounded bg-neutral-950/70 border border-neutral-800/80 text-[11px]">
                        <div class="min-w-0">
                          <div class="font-mono text-neutral-200 truncate">
                            {snap.comfyui_version || snap.comfyui_commit.slice(0, 8)}
                            <span class="text-neutral-500 ml-1">({formatSnapshotDate(snap.created_unix)})</span>
                          </div>
                          <div class="text-[10px] text-neutral-500">
                            {locale.t('settings.performance.comfyui_rollback_meta', { packages: snap.package_count, nodes: snap.custom_node_count })}
                          </div>
                        </div>
                        {#if confirmRollbackId === snap.id}
                          <div class="flex items-center gap-1.5 shrink-0">
                            <button
                              onclick={() => handleComfyuiRollback(snap.id)}
                              disabled={comfyuiUpdateBusy}
                              class="px-2 py-1 bg-amber-600 hover:bg-amber-500 text-white rounded text-[11px] transition-colors cursor-pointer disabled:opacity-50"
                            >
                              {locale.t('settings.performance.comfyui_rollback_confirm')}
                            </button>
                            <button
                              onclick={() => { confirmRollbackId = null; }}
                              disabled={comfyuiUpdateBusy}
                              class="px-2 py-1 bg-neutral-800 hover:bg-neutral-700 text-neutral-300 rounded text-[11px] transition-colors cursor-pointer disabled:opacity-50"
                            >
                              {locale.t('settings.performance.comfyui_rollback_cancel')}
                            </button>
                          </div>
                        {:else}
                          <button
                            onclick={() => { confirmRollbackId = snap.id; }}
                            disabled={comfyuiUpdateBusy}
                            class="px-2 py-1 bg-neutral-800 hover:bg-neutral-700 text-neutral-200 rounded text-[11px] transition-colors cursor-pointer disabled:opacity-50 shrink-0"
                          >
                            {locale.t('settings.performance.comfyui_rollback_button')}
                          </button>
                        {/if}
                      </div>
                    {/each}
                  </div>
                </div>
              {/if}
            </div>
          </div>
          {/if}

          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="keep-alive"
              bind:checked={config.keep_alive}
              onchange={() => { autoSave(); }}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="keep-alive" class="text-sm text-neutral-200">{locale.t('settings.performance.keep_alive')}</label>
              <p class="text-[10px] text-amber-400/80 mt-0.5">{locale.t('settings.performance.keep_alive_warning')}</p>
            </div>
          </div>

          </div>
        </section>
        {/if}

        <!-- Quality Tags (visible to all users) -->
        {#if activeCategory === "quality"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.performance.auto_quality_tags')}
          </div>

          <div class="px-5 pb-5 space-y-4">
          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="auto-quality-tags"
              checked={generation.autoQualityTags}
              onchange={(e) => {
                const target = e.target as HTMLInputElement;
                if (!target.checked) {
                  // Revert — let the popup decide
                  target.checked = true;
                  showQualityTagsWarning = true;
                } else {
                  generation.autoQualityTags = true;
                  generation.saveSettings();
                }
              }}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="auto-quality-tags" class="text-sm text-neutral-200">{locale.t('settings.performance.auto_quality_tags')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.performance.auto_quality_tags_desc')}</p>
            </div>
          </div>

          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="advanced-mode"
              checked={generation.advancedMode}
              onchange={(e) => {
                const target = e.target as HTMLInputElement;
                if (target.checked) {
                  // Revert — confirm via popup before enabling
                  target.checked = false;
                  showAdvancedModeWarning = true;
                } else {
                  generation.advancedMode = false;
                  generation.saveSettings();
                }
              }}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="advanced-mode" class="text-sm text-neutral-200">{locale.t('settings.advanced_mode.label')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.advanced_mode.desc')}</p>
            </div>
          </div>

          {#if generation.autoQualityTags}
          <div class="flex items-start gap-3">
            <input
              type="checkbox"
              id="custom-quality-tags"
              checked={generation.customQualityTagsEnabled}
              onchange={(e) => {
                generation.customQualityTagsEnabled = (e.target as HTMLInputElement).checked;
                generation.saveSettings();
              }}
              class="w-4 h-4 mt-0.5 accent-indigo-500 rounded"
            />
            <div>
              <label for="custom-quality-tags" class="text-sm text-neutral-200">{locale.t('settings.performance.custom_quality_tags')}</label>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.performance.custom_quality_tags_desc')}</p>
            </div>
          </div>

          {#if generation.customQualityTagsEnabled}
          <QualityTagsEditor />
          {/if}
          {/if}
          </div>
        </section>
        {/if}

        <!-- GPU Workers (visible to all users) -->
        {#if activeCategory === "gpu"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.sections.gpu')}
          </div>

          <div class="px-5 pb-5 space-y-4">
            {#if config}
              <div class="rounded-lg border border-neutral-800 bg-neutral-950/50 p-3 space-y-3">
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <p class="text-xs text-neutral-300">{locale.t("settings.gpu.worker_config")}</p>
                  <div class="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-200 hover:border-indigo-500"
                      onclick={addGpuWorker}
                    >
                      {locale.t("common.add")}
                    </button>
                    <button
                      type="button"
                      class="rounded border border-amber-500/40 bg-amber-500/15 px-2 py-1 text-xs text-amber-200 hover:border-amber-400"
                      onclick={() => (colabConnectOpen = true)}
                    >
                      {locale.t("settings.gpu.colab.connect_btn")}
                    </button>
                    <button
                      type="button"
                      class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-200 hover:border-indigo-500"
                      onclick={addRemoteGpuWorker}
                    >
                      {locale.t("settings.gpu.add_remote")}
                    </button>
                    <button
                      type="button"
                      class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-200 hover:border-indigo-500 disabled:opacity-50"
                      onclick={autoDetectGpuWorkers}
                      disabled={workersDetecting}
                    >
                      {workersDetecting ? locale.t("settings.gpu.detecting") : locale.t("settings.gpu.auto_detect")}
                    </button>
                  </div>
                </div>
                {#if !config.gpu_workers || config.gpu_workers.length === 0}
                  <p class="text-[11px] text-neutral-500">{locale.t("settings.gpu.no_workers")}</p>
                {:else}
                  <div class="space-y-2">
                    {#each config.gpu_workers as worker, idx}
                      {#if typeof worker.remote_url === "string"}
                        {@const testState = remoteWorkerTestStates[idx]}
                        {@const urlValid = isValidRemoteWorkerUrl(worker.remote_url)}
                        <div class="rounded border border-neutral-800 bg-neutral-900/60 p-2 space-y-2">
                          <div class="grid grid-cols-1 sm:grid-cols-12 gap-2 items-center">
                            <label class="sm:col-span-3 text-[10px] text-neutral-400">
                              <span class="inline-flex items-center gap-1.5">
                                {locale.t("settings.gpu.field.label")}
                                <span class="rounded bg-indigo-500/20 px-1 py-0.5 text-[9px] text-indigo-300">{locale.t("settings.gpu.remote_badge")}</span>
                                {#if worker.provider === "colab"}
                                  <span class="rounded bg-amber-500/20 px-1 py-0.5 text-[9px] text-amber-300">{locale.t("settings.gpu.colab.badge")}</span>
                                {/if}
                              </span>
                              <input
                                type="text"
                                bind:value={worker.label}
                                onchange={() => saveGpuWorkersConfig()}
                                class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100"
                              />
                            </label>
                            <label class="sm:col-span-5 text-[10px] text-neutral-400">
                              {locale.t("settings.gpu.field.remote_url")}
                              <input
                                type="url"
                                placeholder="http://127.0.0.1:18188"
                                bind:value={worker.remote_url}
                                onchange={() => {
                                  if (urlValid) void saveGpuWorkersConfig();
                                }}
                                class="mt-1 w-full rounded border {urlValid ? 'border-neutral-700' : 'border-red-500/70'} bg-neutral-800 px-2 py-1 text-xs font-mono text-neutral-100"
                              />
                            </label>
                            <div class="sm:col-span-4 flex flex-wrap items-center justify-end gap-2 pt-1 sm:pt-3">
                              <label
                                class="inline-flex items-center gap-1 text-[10px] text-neutral-300"
                                title={locale.t("settings.gpu.on_demand_tip")}
                              >
                                <input
                                  type="checkbox"
                                  checked={worker.on_demand ?? false}
                                  onchange={(e) => {
                                    worker.on_demand = (e.target as HTMLInputElement).checked;
                                    void saveGpuWorkersConfig();
                                  }}
                                  class="accent-indigo-500"
                                />
                                {locale.t("settings.gpu.on_demand")}
                              </label>
                              <label class="inline-flex items-center gap-1 text-[10px] text-neutral-300">
                                <input
                                  type="checkbox"
                                  bind:checked={worker.enabled}
                                  onchange={() => saveGpuWorkersConfig()}
                                  class="accent-indigo-500"
                                />
                                {locale.t("settings.gpu.enabled_label")}
                              </label>
                              <button
                                type="button"
                                class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-200 hover:border-indigo-500 disabled:opacity-50"
                                disabled={!urlValid || testState?.testing}
                                onclick={() => handleTestRemoteWorker(idx)}
                              >
                                {testState?.testing ? locale.t("settings.gpu.testing") : locale.t("settings.gpu.test")}
                              </button>
                              <button type="button" class="text-xs text-red-300 hover:text-red-200" onclick={() => removeGpuWorker(idx)}>{locale.t("common.delete")}</button>
                            </div>
                          </div>
                          <div class="grid grid-cols-1 sm:grid-cols-12 gap-2 items-center pt-1">
                            <label class="sm:col-span-5 text-[10px] text-neutral-400">
                              {locale.t("settings.gpu.colab.bearer_token")}
                              <input
                                type="password"
                                value={worker.auth_token ?? ""}
                                placeholder={locale.t("settings.gpu.colab.bearer_token_placeholder")}
                                autocomplete="off"
                                spellcheck="false"
                                onchange={(e) => {
                                  const raw = (e.target as HTMLInputElement).value.trim();
                                  worker.auth_token = raw || null;
                                  void saveGpuWorkersConfig();
                                }}
                                class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs font-mono text-neutral-100"
                              />
                            </label>
                            {#if worker.provider === "colab"}
                              <label class="sm:col-span-3 text-[10px] text-neutral-400">
                                {locale.t("settings.gpu.colab.idle_shutdown")}
                                <select
                                  value={worker.idle_shutdown_minutes ?? 15}
                                  onchange={(e) => {
                                    const mins = Number((e.target as HTMLSelectElement).value);
                                    if (Number.isFinite(mins)) void handleColabIdleChange(idx, mins);
                                  }}
                                  class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100"
                                >
                                  <option value={5}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "5" })}</option>
                                  <option value={15}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "15" })}</option>
                                  <option value={30}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "30" })}</option>
                                  <option value={60}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "60" })}</option>
                                  <option value={120}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "120" })}</option>
                                  <option value={0}>{locale.t("settings.gpu.colab.idle_off")}</option>
                                </select>
                              </label>
                              <div class="sm:col-span-4 flex items-center justify-end gap-2 pt-3">
                                {#if colabStopConfirmIdx === idx}
                                  <button
                                    type="button"
                                    disabled={colabBusyIdx === idx}
                                    class="rounded bg-red-600 px-2 py-1 text-[11px] font-medium text-white hover:bg-red-500 disabled:opacity-50"
                                    onclick={() => handleColabStop(idx)}
                                  >
                                    {colabBusyIdx === idx ? locale.t("settings.gpu.colab.stopping") : locale.t("settings.gpu.colab.confirm_stop")}
                                  </button>
                                  <button
                                    type="button"
                                    class="text-[11px] text-neutral-400 hover:text-neutral-200"
                                    onclick={() => (colabStopConfirmIdx = null)}
                                  >
                                    {locale.t("common.cancel")}
                                  </button>
                                {:else}
                                  <button
                                    type="button"
                                    class="rounded border border-red-500/40 bg-red-500/10 px-2 py-1 text-[11px] text-red-300 hover:border-red-400"
                                    onclick={() => (colabStopConfirmIdx = idx)}
                                  >
                                    {locale.t("settings.gpu.colab.stop_runtime")}
                                  </button>
                                {/if}
                              </div>
                            {/if}
                          </div>
                          {#if colabActionError[idx]}
                            <p class="text-[11px] text-red-400">{colabActionError[idx]}</p>
                          {/if}
                          {#if !urlValid}
                            <p class="text-[11px] text-red-400">{locale.t("settings.gpu.invalid_remote_url")}</p>
                          {:else if testState?.result}
                            {#if testState.result.ok}
                              <p class="text-[11px] text-green-400">
                                {locale.t("settings.gpu.test_ok", {
                                  device: testState.result.device_name || locale.t("settings.gpu.remote_default_label"),
                                  vram: testState.result.vram_total_mb ? `${Math.round(testState.result.vram_total_mb / 1024)} GB` : "—",
                                })}
                              </p>
                            {:else}
                              <p class="text-[11px] text-red-400">
                                {locale.t("settings.gpu.test_failed", { error: testState.result.error || "Unknown error" })}
                              </p>
                            {/if}
                          {/if}
                        </div>
                      {:else}
                        <div class="grid grid-cols-1 sm:grid-cols-12 gap-2 items-center rounded border border-neutral-800 bg-neutral-900/60 p-2">
                          <label class="sm:col-span-2 text-[10px] text-neutral-400">
                            {locale.t("settings.gpu.field.gpu")}
                            <input type="number" bind:value={worker.gpu_index} oninput={() => saveGpuWorkersConfig()} class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100" />
                          </label>
                          <label class="sm:col-span-2 text-[10px] text-neutral-400">
                            {locale.t("settings.gpu.field.port")}
                            <input type="number" bind:value={worker.port} oninput={() => saveGpuWorkersConfig()} class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100" />
                          </label>
                          <label class="sm:col-span-4 text-[10px] text-neutral-400">
                            {locale.t("settings.gpu.field.label")}
                            <input type="text" bind:value={worker.label} oninput={() => saveGpuWorkersConfig()} class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100" />
                          </label>
                          <label class="sm:col-span-2 text-[10px] text-neutral-400">
                            {locale.t("settings.gpu.vram")}
                            <select bind:value={worker.vram_mode} onchange={() => saveGpuWorkersConfig()} class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100">
                              <option value="">{locale.t("settings.gpu.vram_mode.default")}</option>
                              <option value="high">{locale.t("settings.gpu.vram_mode.high")}</option>
                              <option value="normal">{locale.t("settings.gpu.vram_mode.normal")}</option>
                              <option value="low">{locale.t("settings.gpu.vram_mode.low")}</option>
                              <option value="none">{locale.t("settings.gpu.vram_mode.none")}</option>
                            </select>
                          </label>
                          <div class="sm:col-span-2 flex items-center justify-end gap-2">
                            <label class="inline-flex items-center gap-1 text-[10px] text-neutral-300">
                              <input type="checkbox" bind:checked={worker.enabled} onchange={() => saveGpuWorkersConfig()} class="accent-indigo-500" />
                              {locale.t("settings.gpu.enabled_label")}
                            </label>
                            <button type="button" class="text-xs text-red-300 hover:text-red-200" onclick={() => removeGpuWorker(idx)}>{locale.t("common.delete")}</button>
                          </div>
                        </div>
                      {/if}
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}
            <GpuStatusPanel />
          </div>
          <ColabConnectModal
            open={colabConnectOpen}
            onClose={() => (colabConnectOpen = false)}
            onConnected={handleColabConnected}
          />
        </section>
        {/if}

        <!-- Model Management (mods/admins) -->
        {#if canManageServer && activeCategory === "models"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.models.manage')}
          </div>

          <div class="px-5 pb-5">
            <button
              type="button"
              onclick={() => (showModelManager = true)}
              class="w-full flex items-center justify-between rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-2 text-left text-sm text-neutral-200 transition-colors hover:border-indigo-500 hover:text-indigo-300"
            >
              <span>
                <span class="block text-sm font-medium">{locale.t('settings.models.title')}</span>
                <span class="block text-[10px] text-neutral-500">{locale.t('settings.models.manage_desc')}</span>
              </span>
              <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/><path d="M9 15h6"/><path d="M12 12v6"/></svg>
            </button>
          </div>
        </section>
        {/if}

        <!-- Model Requests (mods/admins) -->
        {#if canManageServer && activeCategory === "modelRequests"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.sections.model_requests')}
          </div>

          <div class="px-5 pb-5">
            <ModelRequestsPanel {userRole} />
          </div>
        </section>
        {/if}

        <!-- Paths (admin only) -->
        {#if isAdmin && activeCategory === "paths"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.paths.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">

          <!-- Open Model Folders -->
          <OpenModelFolders />

          <!-- Move Installation (desktop only: requires get_install_path and move_installation IPC) -->
          {#if isTauri}
          <div class="rounded-lg border border-neutral-800 bg-neutral-950/50 p-3 space-y-2">
            <div class="flex items-center justify-between">
              <p class="text-xs text-neutral-400">{locale.t('settings.paths.data_location')}</p>
            </div>
            {#if currentInstallPath}
              <p class="text-xs text-neutral-500 font-mono truncate" title={currentInstallPath}>{currentInstallPath}</p>
            {/if}

            {#if moveSuccess}
              <div class="rounded border border-green-800/50 bg-green-900/20 px-2 py-1.5 text-[11px] text-green-300">
                {locale.t('settings.paths.move_success')}
              </div>
            {/if}

            {#if !moving}
              <div class="flex gap-1.5">
                <input
                  type="text"
                  bind:value={moveTargetPath}
                  class="flex-1 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-1.5 text-sm text-neutral-100 placeholder-neutral-500"
                  placeholder={locale.t('settings.paths.new_location_placeholder')}
                />
                <button
                  onclick={browseMoveTarget}
                  class="px-2 py-1.5 rounded-lg border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors text-xs"
                >
                  {locale.t('common.browse')}
                </button>
              </div>
              {#if moveTargetPath.trim()}
                <button
                  onclick={moveInstallation}
                  class="w-full px-3 py-2 text-xs rounded bg-amber-600 hover:bg-amber-500 text-white transition-colors"
                >
                  {locale.t('settings.paths.move_button')}
                </button>
                <p class="text-[10px] text-amber-400/70">{locale.t('settings.paths.move_warning')}</p>
              {/if}
            {:else}
              <div class="flex items-center gap-2 text-xs text-neutral-400">
                <div class="w-3.5 h-3.5 border-2 border-indigo-400 border-t-transparent rounded-full animate-spin shrink-0"></div>
                <span>{moveProgress}</span>
              </div>
            {/if}

            {#if moveError}
              <div class="rounded border border-red-800/50 bg-red-900/20 px-2 py-1.5 text-[11px] text-red-300">{moveError}</div>
            {/if}
          </div>
          {/if}

          <!-- Rerun Setup Wizard (desktop host only; setup installs locally) -->
          {#if isTauri}
          <div class="rounded-lg border border-neutral-800 bg-neutral-950/50 p-3 space-y-2">
            <p class="text-xs text-neutral-400">{locale.t('settings.paths.rerun_setup')}</p>
            <p class="text-[10px] text-neutral-500">{locale.t('settings.paths.rerun_setup_desc')}</p>
            {#if showRerunSetupConfirm}
              <p class="text-[11px] text-amber-300">{locale.t('settings.paths.rerun_setup_confirm')}</p>
              <div class="flex gap-2">
                <button
                  class="flex-1 px-3 py-2 text-xs rounded bg-neutral-700 hover:bg-neutral-600 text-neutral-300 transition-colors"
                  onclick={() => (showRerunSetupConfirm = false)}
                >{locale.t('common.cancel')}</button>
                <button
                  class="flex-1 px-3 py-2 text-xs rounded bg-amber-600 hover:bg-amber-500 text-white transition-colors"
                  onclick={rerunSetup}
                >{locale.t('settings.paths.rerun_setup')}</button>
              </div>
            {:else}
              <button
                class="w-full px-3 py-2 text-xs rounded bg-amber-600 hover:bg-amber-500 text-white transition-colors"
                onclick={() => (showRerunSetupConfirm = true)}
              >{locale.t('settings.paths.rerun_setup')}</button>
            {/if}
          </div>
          {/if}

          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.paths.comfyui_install')}</label>
            <input
              type="text"
              bind:value={config.comfyui_path}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
              placeholder={locale.t('settings.paths.comfyui_placeholder')}
            />
          </div>

          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.paths.venv')}</label>
            <input
              type="text"
              bind:value={config.venv_path}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
              placeholder={locale.t('settings.paths.venv_placeholder')}
            />
          </div>

          <div>
            <div class="flex items-center justify-between mb-1">
              <label class="block text-xs text-neutral-400">{locale.t('settings.paths.shared_model_dirs')}<span class="text-amber-400">*</span></label>
              <div class="flex gap-1.5">
                {#if isTauri}
                <button
                  class="px-2 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-400 hover:border-indigo-500 hover:text-indigo-300 transition-colors"
                  onclick={scanForModelDirs}
                  disabled={scanningModelDirs}
                >
                  {scanningModelDirs ? locale.t('settings.paths.scanning') : locale.t('settings.paths.auto_detect')}
                </button>
                {/if}
                <button
                  class="px-2 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-400 hover:border-indigo-500 hover:text-indigo-300 transition-colors"
                  onclick={() => {
                    if (config) {
                      const current = config.extra_model_paths ?? "";
                      config.extra_model_paths = current ? current + "\n" : "";
                      checkRestartNeeded();
                    }
                  }}
                  title={locale.t('settings.paths.add_model_dir_title')}
                >
                  {locale.t('settings.paths.add_directory')}
                </button>
              </div>
            </div>
            {#each (config.extra_model_paths ?? "").split("\n") as dirPath, i}
              <div class="flex gap-1.5 mb-1.5">
                <input
                  type="text"
                  value={dirPath}
                  oninput={(e) => {
                    if (config) {
                      const paths = (config.extra_model_paths ?? "").split("\n");
                      paths[i] = (e.target as HTMLInputElement).value;
                      config.extra_model_paths = paths.join("\n") || null;
                      checkRestartNeeded();
                    }
                  }}
                  class="flex-1 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                  placeholder={locale.t('settings.paths.extra_model_placeholder')}
                />
                <button
                  class="px-2 py-2 rounded-lg border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors text-xs"
                  onclick={() => browseModelDir(i)}
                  title={locale.t('settings.paths.browse_model_dir_title')}
                >
                  {locale.t('common.browse')}
                </button>
                {#if (config.extra_model_paths ?? "").split("\n").length > 1}
                  <button
                    class="px-2 py-2 rounded-lg border border-neutral-700 text-neutral-400 hover:border-red-500 hover:text-red-300 transition-colors text-xs"
                    onclick={() => {
                      if (config) {
                        const paths = (config.extra_model_paths ?? "").split("\n");
                        paths.splice(i, 1);
                        config.extra_model_paths = paths.join("\n") || null;
                        checkRestartNeeded();
                      }
                    }}
                    title={locale.t('settings.paths.remove_model_dir_title')}
                  >
                    &times;
                  </button>
                {/if}
              </div>
            {/each}
            <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.paths.model_dirs_desc')}</p>

            {#if detectedModelDirs.length > 0}
              <div class="mt-2 space-y-1">
                <p class="text-[10px] text-neutral-500">{locale.t('settings.paths.found_dirs')}</p>
                {#each detectedModelDirs as dir}
                  <div class="flex items-center gap-1.5">
                    <button
                      class="flex-1 text-left px-2 py-1.5 rounded border border-neutral-700/50 bg-neutral-800/50 hover:border-indigo-500/50 transition-colors"
                      onclick={() => addDetectedModelDir(dir.path)}
                      title={locale.t('settings.paths.click_to_add')}
                    >
                      <p class="text-[11px] text-neutral-300 truncate">{dir.path}</p>
                      <p class="text-[10px] text-neutral-500">
                        {dir.tool}
                        {#if dir.has_checkpoints} · {locale.t('settings.paths.checkpoints')}{/if}
                        {#if dir.has_loras} · {locale.t('settings.paths.loras')}{/if}
                        {#if dir.has_vae} · {locale.t('settings.paths.vaes')}{/if}
                      </p>
                    </button>
                  </div>
                {/each}
              </div>
            {/if}
          </div>

          <div>
            <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.paths.extra_args')}<span class="text-amber-400">*</span></label>
            <input
              type="text"
              value={config.extra_args.join(" ")}
              oninput={(e) => {
                if (config) {
                  const val = (e.target as HTMLInputElement).value;
                  config.extra_args = val ? val.split(/\s+/) : [];
                  checkRestartNeeded();
                }
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
              placeholder={locale.t('settings.paths.extra_args_placeholder')}
            />
            <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.paths.extra_args_desc')}</p>
          </div>
          </div>
        </section>
        {/if}

        <!-- Notifications -->
        {#if activeCategory === "notifications"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.notifications.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">

            <!-- OS desktop notifications -->
            <div>
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  class="w-4 h-4 rounded accent-indigo-500"
                  checked={generation.osNotificationsEnabled}
                  onchange={(e) => {
                    handleOsNotificationsToggle((e.target as HTMLInputElement).checked);
                  }}
                />
                <span class="text-sm text-neutral-200">{locale.t('settings.notifications.os_enabled_label')}</span>
              </label>
              <p class="text-[10px] text-neutral-500 mt-1 ml-6">{locale.t('settings.notifications.os_enabled_desc')}</p>
              {#if osNotifPermissionDenied}
                <p class="text-[10px] text-red-400 mt-1 ml-6">{locale.t('settings.notifications.permission_denied')}</p>
              {/if}
            </div>

            <!-- Only when unfocused -->
            {#if generation.osNotificationsEnabled}
            <div>
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  class="w-4 h-4 rounded accent-indigo-500"
                  checked={generation.osNotifyOnlyWhenUnfocused}
                  onchange={(e) => {
                    generation.osNotifyOnlyWhenUnfocused = (e.target as HTMLInputElement).checked;
                    generation.saveSettings();
                  }}
                />
                <span class="text-sm text-neutral-200">{locale.t('settings.notifications.os_unfocused_label')}</span>
              </label>
              <p class="text-[10px] text-neutral-500 mt-1 ml-6">{locale.t('settings.notifications.os_unfocused_desc')}</p>
            </div>
            {/if}

            <!-- Finish chime -->
            <div>
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  class="w-4 h-4 rounded accent-indigo-500"
                  checked={generation.finishSound}
                  onchange={(e) => {
                    generation.finishSound = (e.target as HTMLInputElement).checked;
                    generation.saveSettings();
                    if (generation.finishSound) playFinishChime();
                  }}
                />
                <span class="text-sm text-neutral-200">{locale.t('settings.notifications.finish_sound_label')}</span>
              </label>
            </div>

          </div>
        </section>
        {/if}

        <!-- Keyboard Shortcuts -->
        {#if activeCategory === "shortcuts"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between gap-3 p-5 text-sm font-medium text-neutral-200 border-b border-neutral-800/80">
            <div class="flex items-center gap-1.5">
              <span>{locale.t('settings.shortcuts.title')}</span>
              <InfoTip text={locale.t('settings.shortcuts.tip')} />
            </div>
            <button
              type="button"
              disabled={Object.keys(shortcuts.customBindings).length === 0}
              onclick={() => {
                recordingShortcutId = null;
                pendingShortcutConflict = null;
                shortcuts.resetAll();
              }}
              class="px-3 py-1 rounded-lg border border-neutral-700 bg-neutral-800 hover:bg-neutral-700 text-xs text-neutral-200 transition-colors disabled:opacity-40 disabled:cursor-not-allowed"
            >
              {locale.t('settings.shortcuts.reset_all')}
            </button>
          </div>

          <div class="p-5 space-y-5">
            {#each SHORTCUT_SCOPES as scope (scope)}
              {@const defs = DEFAULT_SHORTCUTS.filter((d) => d.scope === scope)}
              {#if defs.length > 0}
                <div>
                  <h3 class="mb-2 text-xs font-semibold uppercase tracking-wider text-indigo-300">
                    {locale.t(shortcutScopeLabelKey[scope])}
                  </h3>
                  <div class="divide-y divide-neutral-800/80 rounded-lg border border-neutral-800 bg-neutral-950/40">
                    {#each defs as def (def.id)}
                      {@const combo = shortcuts.effectiveCombo(def.id)}
                      {@const customized = shortcuts.isCustomized(def.id)}
                      {@const isRecording = recordingShortcutId === def.id}
                      {@const parts = splitComboParts(combo, shortcutIsMac)}
                      <div class="px-3.5 py-2.5">
                        <div class="flex items-center justify-between gap-3">
                          <div class="flex min-w-0 items-center gap-2">
                            <span class="truncate text-xs text-neutral-200">{locale.t(def.labelKey)}</span>
                            {#if def.readOnly}
                              <span
                                class="shrink-0 rounded border border-neutral-700/80 bg-neutral-800/80 px-1.5 py-0.5 text-[10px] text-neutral-400"
                                title={locale.t('shortcuts.read_only_tip')}
                              >
                                {locale.t('shortcuts.read_only')}
                              </span>
                            {:else if customized}
                              <span class="shrink-0 rounded border border-indigo-500/40 bg-indigo-500/15 px-1.5 py-0.5 text-[10px] text-indigo-300">
                                {locale.t('shortcuts.customized')}
                              </span>
                            {/if}
                          </div>

                          <div class="flex shrink-0 items-center gap-2">
                            {#if def.readOnly}
                              <div class="flex items-center gap-1 opacity-80">
                                {#each parts as part, idx (idx)}
                                  {#if idx > 0}
                                    <span class="text-[10px] text-neutral-500">+</span>
                                  {/if}
                                  <kbd class="inline-flex min-w-6 items-center justify-center rounded border border-neutral-700 bg-neutral-800 px-1.5 py-0.5 font-mono text-[11px] text-neutral-300">
                                    {part}
                                  </kbd>
                                {/each}
                              </div>
                            {:else}
                              <button
                                type="button"
                                onclick={() => startRecordingShortcut(def.id)}
                                title={locale.t('shortcuts.click_to_record')}
                                class="inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-xs transition-colors {isRecording
                                  ? 'border-indigo-400 bg-indigo-500/20 text-indigo-200 animate-pulse'
                                  : customized
                                    ? 'border-indigo-500/50 bg-indigo-500/10 text-indigo-200 hover:border-indigo-400'
                                    : 'border-neutral-700 bg-neutral-800/80 text-neutral-200 hover:border-neutral-500'}"
                              >
                                {#if isRecording}
                                  <span class="font-mono text-[11px]">{locale.t('shortcuts.recording')}</span>
                                {:else}
                                  {#each parts as part, idx (idx)}
                                    {#if idx > 0}
                                      <span class="text-[10px] text-neutral-500">+</span>
                                    {/if}
                                    <kbd class="font-mono text-[11px]">{part}</kbd>
                                  {/each}
                                {/if}
                              </button>

                              {#if customized}
                                <button
                                  type="button"
                                  onclick={() => {
                                    if (pendingShortcutConflict?.actionId === def.id) {
                                      pendingShortcutConflict = null;
                                    }
                                    shortcuts.resetBinding(def.id);
                                  }}
                                  class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-300 hover:bg-neutral-700 hover:text-neutral-100 transition-colors"
                                  title={locale.t('common.reset')}
                                >
                                  {locale.t('common.reset')}
                                </button>
                              {/if}
                            {/if}
                          </div>
                        </div>

                        {#if pendingShortcutConflict?.actionId === def.id}
                          {@const conflictState = pendingShortcutConflict}
                          <div class="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-200">
                            <span>
                              {locale.t('shortcuts.conflict', {
                                combo: formatCombo(conflictState.combo, shortcutIsMac),
                                action: locale.t(conflictState.conflict.def.labelKey),
                              })}
                            </span>
                            <div class="flex items-center gap-1.5">
                              {#if !conflictState.conflict.def.readOnly}
                                <button
                                  type="button"
                                  onclick={() => {
                                    shortcuts.swapBindings(
                                      conflictState.actionId,
                                      conflictState.combo,
                                      conflictState.conflict.conflictingId,
                                    );
                                    pendingShortcutConflict = null;
                                  }}
                                  class="rounded bg-amber-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-amber-500 transition-colors"
                                >
                                  {locale.t('shortcuts.swap')}
                                </button>
                              {/if}
                              <button
                                type="button"
                                onclick={() => (pendingShortcutConflict = null)}
                                class="rounded border border-neutral-700 bg-neutral-800 px-2.5 py-1 text-[11px] text-neutral-200 hover:bg-neutral-700 transition-colors"
                              >
                                {locale.t('common.cancel')}
                              </button>
                            </div>
                          </div>
                        {/if}
                      </div>
                    {/each}
                  </div>
                </div>
              {/if}
            {/each}
          </div>
        </section>
        {/if}

        <!-- Gallery -->
        {#if activeCategory === "gallery"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.gallery.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">

            {#if isAdmin}
            <!-- Gallery storage location -->
            <div>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.gallery.storage_label')}</label>
              <p class="text-[10px] text-neutral-500 mb-2">{locale.t('settings.gallery.storage_desc')}</p>
              <div class="flex gap-1.5 items-center">
                <div class="flex-1 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-300 truncate select-text" title={galleryPathDisplay}>
                  {#if config?.gallery_path}
                    <span class="text-indigo-400 text-[10px] uppercase mr-1.5">{locale.t('settings.gallery.storage_custom')}</span>
                  {:else}
                    <span class="text-neutral-500 text-[10px] uppercase mr-1.5">{locale.t('settings.gallery.storage_default')}</span>
                  {/if}
                  {galleryPathDisplay}
                </div>
                <button
                  class="px-3 py-2 rounded-lg border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors text-xs whitespace-nowrap"
                  disabled={galleryPathSaving}
                  onclick={handleBrowseGalleryPath}
                >
                  {locale.t('common.browse')}
                </button>
                {#if config?.gallery_path}
                  <button
                    class="px-2 py-2 rounded-lg border border-neutral-700 text-neutral-400 hover:border-red-500 hover:text-red-300 transition-colors text-xs whitespace-nowrap"
                    disabled={galleryPathSaving}
                    onclick={handleResetGalleryPath}
                    title={locale.t('settings.gallery.storage_reset_title')}
                  >
                    {locale.t('settings.gallery.storage_reset')}
                  </button>
                {/if}
              </div>
              {#if galleryPathMessage}
                <p class="mt-1.5 text-[11px] text-amber-400">{galleryPathMessage}</p>
              {/if}
            </div>

            <!-- Never expire gallery images -->
            <div>
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  class="w-4 h-4 rounded accent-indigo-500"
                  bind:checked={config.gallery_never_expire}
                  onchange={() => { autoSave(); }}
                />
                <span class="text-sm text-neutral-200">{locale.t('settings.gallery.never_expire_label')}</span>
              </label>
              <p class="text-[10px] text-neutral-500 mt-1 ml-6">{locale.t('settings.gallery.never_expire_desc')}</p>
            </div>
            {/if}

            <!-- Manual save mode -->
            <div>
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  class="w-4 h-4 rounded accent-indigo-500"
                  checked={generation.manualSaveMode}
                  onchange={(e) => {
                    const checked = (e.target as HTMLInputElement).checked;
                    generation.manualSaveMode = checked;
                    generation.saveSettings();
                    if (config) {
                      config.manual_save_mode = checked;
                      void autoSave();
                    }
                  }}
                />
                <span class="text-sm text-neutral-200">{locale.t('settings.gallery.manual_save_label')}</span>
              </label>
              <p class="text-[10px] text-neutral-500 mt-1 ml-6">{locale.t('settings.gallery.manual_save_desc')}</p>
            </div>

            <!-- Save pre-upscale image (advanced) -->
            <div>
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  class="w-4 h-4 rounded accent-indigo-500"
                  checked={generation.savePreUpscaleImage}
                  onchange={(e) => {
                    generation.savePreUpscaleImage = (e.target as HTMLInputElement).checked;
                    generation.saveSettings();
                  }}
                />
                <span class="text-sm text-neutral-200">{locale.t('settings.gallery.save_pre_upscale_label')}</span>
              </label>
              <p class="text-[10px] text-neutral-500 mt-1 ml-6">{locale.t('settings.gallery.save_pre_upscale_desc')}</p>
            </div>

            {#if generation.manualSaveMode && isAdmin}
            <!-- Save directories -->
            <div>
              <div class="flex items-center justify-between mb-1.5">
                <label class="text-xs text-neutral-400">{locale.t('settings.gallery.save_dirs_label')}</label>
                <button
                  class="px-2 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-400 hover:border-indigo-500 hover:text-indigo-300 transition-colors"
                  onclick={() => {
                    generation.autoSaveDirs = [...generation.autoSaveDirs, ""];
                    generation.saveSettings();
                  }}
                  title={locale.t('settings.gallery.add_save_dir_title')}
                >
                  {locale.t('settings.gallery.add_save_dir')}
                </button>
              </div>
              {#each generation.autoSaveDirs as dir, i}
                <div class="flex gap-1.5 mb-1.5">
                  <input
                    type="text"
                    value={dir}
                    oninput={(e) => {
                      const dirs = [...generation.autoSaveDirs];
                      dirs[i] = (e.target as HTMLInputElement).value;
                      generation.autoSaveDirs = dirs;
                      generation.saveSettings();
                    }}
                    class="flex-1 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                    placeholder={locale.t('settings.gallery.save_dir_placeholder')}
                  />
                  <button
                    class="px-2 py-2 rounded-lg border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors text-xs"
                    onclick={() => browseSaveDir(i)}
                    title={locale.t('settings.gallery.browse_save_dir_title')}
                  >
                    {locale.t('common.browse')}
                  </button>
                  {#if generation.autoSaveDirs.length > 1}
                    <button
                      class="px-2 py-2 rounded-lg border border-neutral-700 text-neutral-400 hover:border-red-500 hover:text-red-300 transition-colors text-xs"
                      onclick={() => {
                        generation.autoSaveDirs = generation.autoSaveDirs.filter((_, j) => j !== i);
                        generation.saveSettings();
                      }}
                      title={locale.t('settings.gallery.remove_save_dir_title')}
                    >
                      &times;
                    </button>
                  {/if}
                </div>
              {/each}
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.gallery.save_dirs_desc')}</p>
            </div>
            {/if}

            {#if isAdmin}
            <!-- Import from external directory -->
            <div>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.gallery.import_label')}</label>
              <p class="text-[10px] text-neutral-500 mb-2">{locale.t('settings.gallery.import_desc')}</p>
              <button
                class="px-4 py-2 text-sm font-medium rounded-lg transition-colors {importBusy ? 'bg-neutral-700 text-neutral-400 cursor-not-allowed' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
                disabled={importBusy}
                onclick={handleImportDirectory}
              >
                {#if importBusy}
                  {locale.t('settings.gallery.importing')}
                {:else}
                  {locale.t('settings.gallery.choose_directory')}
                {/if}
              </button>

              {#if importResult}
                <div class="mt-2 p-3 rounded-lg bg-neutral-800 border border-neutral-700 text-sm">
                  <p class="text-green-400">{locale.t('settings.gallery.imported_count', { count: importResult.imported })}</p>
                  {#if importResult.skipped > 0}
                    <p class="text-neutral-400">{locale.t('settings.gallery.skipped_count', { count: importResult.skipped })}</p>
                  {/if}
                  {#if importResult.failed > 0}
                    <p class="text-red-400">{locale.t('settings.gallery.failed_count', { count: importResult.failed })}</p>
                  {/if}
                </div>
              {/if}

              {#if importError}
                <p class="mt-2 text-sm text-red-400">{importError}</p>
              {/if}
            </div>

            {#if isTauri}
            <!-- Linked folders: shown in the gallery in place, not copied -->
            <div>
              <div class="flex items-center justify-between mb-1">
                <span class="text-xs text-neutral-400">{locale.t('settings.gallery.linked_label')}</span>
                <button
                  class="px-2 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-400 hover:border-indigo-500 hover:text-indigo-300 transition-colors disabled:opacity-50"
                  disabled={linkedFoldersBusy}
                  onclick={handleAddLinkedFolder}
                >
                  {locale.t('settings.gallery.linked_add')}
                </button>
              </div>
              <p class="text-[10px] text-neutral-500 mb-2">{locale.t('settings.gallery.linked_desc')}</p>
              {#each config.linked_gallery_folders ?? [] as folder (folder)}
                <div class="flex gap-1.5 mb-1.5 items-center">
                  <div class="flex-1 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-300 truncate select-text" title={folder}>{folder}</div>
                  <button
                    class="px-2 py-2 rounded-lg border border-neutral-700 text-neutral-400 hover:border-red-500 hover:text-red-300 transition-colors text-xs disabled:opacity-50"
                    disabled={linkedFoldersBusy}
                    onclick={() => handleRemoveLinkedFolder(folder)}
                    title={locale.t('settings.gallery.linked_remove')}
                    aria-label={locale.t('settings.gallery.linked_remove')}
                  >
                    &times;
                  </button>
                </div>
              {:else}
                <p class="text-[11px] text-neutral-500 italic">{locale.t('settings.gallery.linked_none')}</p>
              {/each}
            </div>
            {/if}

            <div class="rounded-lg bg-neutral-800/50 border border-neutral-700/50 p-3">
              <p class="text-[11px] text-neutral-400 leading-relaxed">
                <strong class="text-neutral-300">{locale.t('settings.gallery.supported_sources').split(':')[0]}:</strong> {locale.t('settings.gallery.supported_sources').split(':').slice(1).join(':').trim()}
              </p>
              <p class="text-[11px] text-neutral-400 mt-1.5 leading-relaxed">
                <strong class="text-neutral-300">{locale.t('settings.gallery.metadata_support').split(':')[0]}:</strong> {locale.t('settings.gallery.metadata_support').split(':').slice(1).join(':').trim()}
              </p>
            </div>
            {/if}

            <!-- NSFW auto-flag (visible to all users; per account) -->
            <div>
              <label class="flex items-center gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  class="w-4 h-4 rounded accent-indigo-500"
                  checked={gallery.nsfwAutoFlag}
                  onchange={(e) => gallery.setNsfwAutoFlag((e.target as HTMLInputElement).checked)}
                />
                <span class="text-sm text-neutral-200">{locale.t('settings.gallery.nsfw_auto_label')}</span>
              </label>
              <p class="text-[10px] text-neutral-500 mt-1 ml-6">{locale.t('settings.gallery.nsfw_auto_desc')}</p>
              {#if gallery.nsfwAutoFlag}
                <div class="ml-6 mt-2">
                  <label for="nsfw-keywords" class="block text-xs text-neutral-400 mb-1">{locale.t('settings.gallery.nsfw_keywords_label')}</label>
                  <textarea
                    id="nsfw-keywords"
                    rows="2"
                    bind:value={nsfwKeywordsText}
                    onblur={commitNsfwKeywords}
                    class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
                  ></textarea>
                  <button
                    class="mt-1 px-2 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-400 hover:border-neutral-500 transition-colors"
                    onclick={resetNsfwKeywords}
                  >
                    {locale.t('settings.gallery.nsfw_keywords_reset')}
                  </button>
                </div>
              {/if}
            </div>

            <!-- Artist image cache (visible to all users) -->
            <div>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.gallery.artist_cache_label')}</label>
              <p class="text-[10px] text-neutral-500 mb-2">{locale.t('settings.gallery.artist_cache_desc')}</p>
              <div class="flex items-center gap-3">
                <button
                  class="px-3 py-1.5 text-xs rounded-lg border transition-colors {cacheClearBusy ? 'border-neutral-700 text-neutral-500 cursor-not-allowed' : 'border-red-800/60 text-red-400 hover:border-red-600 hover:text-red-300'}"
                  disabled={cacheClearBusy}
                  onclick={handleClearArtistCache}
                >
                  {cacheClearBusy ? locale.t('settings.gallery.artist_cache_clearing') : locale.t('settings.gallery.artist_cache_clear')}
                </button>
                {#if cacheClearCount !== null}
                  <span class="text-[10px] text-neutral-500">
                    {cacheClearCount === 0
                      ? locale.t('settings.gallery.artist_cache_empty')
                      : locale.t('settings.gallery.artist_cache_count', { count: String(cacheClearCount) })}
                  </span>
                {/if}
                {#if cacheClearDone}
                  <span class="text-[10px] text-green-400">{locale.t('settings.gallery.artist_cache_cleared')}</span>
                {/if}
              </div>
            </div>
          </div>
        </section>
        {/if}

        <!-- Autocomplete -->
        {#if activeCategory === "autocomplete"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.autocomplete.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">
            <!-- Enabled toggle -->
            <label class="flex items-center justify-between gap-3 cursor-pointer">
              <div>
                <p class="text-sm text-neutral-200">{locale.t('settings.autocomplete.enabled')}</p>
                <p class="text-[11px] text-neutral-500 mt-0.5">{locale.t('settings.autocomplete.enabled_desc')}</p>
              </div>
              <button
                class="relative w-10 h-5 rounded-full transition-colors shrink-0 {autocomplete.enabled ? 'bg-indigo-600' : 'bg-neutral-700'}"
                onclick={() => { autocomplete.enabled = !autocomplete.enabled; autocomplete.saveSettings(); }}
                role="switch"
                aria-checked={autocomplete.enabled}
                aria-label={locale.t('settings.autocomplete.enabled')}
                title={locale.t('settings.autocomplete.enabled')}
              >
                <span class="absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform {autocomplete.enabled ? 'translate-x-5' : ''}"></span>
              </button>
            </label>

            <label class="flex items-center justify-between gap-3 cursor-pointer">
              <div>
                <p class="text-sm text-neutral-200">{locale.t('settings.autocomplete.clickable_overlay')}</p>
                <p class="text-[11px] text-neutral-500 mt-0.5">{locale.t('settings.autocomplete.clickable_overlay_desc')}</p>
              </div>
              <button
                class="relative w-10 h-5 rounded-full transition-colors shrink-0 {autocomplete.clickableOverlayEnabled ? 'bg-indigo-600' : 'bg-neutral-700'}"
                onclick={() => { autocomplete.clickableOverlayEnabled = !autocomplete.clickableOverlayEnabled; autocomplete.saveSettings(); }}
                role="switch"
                aria-checked={autocomplete.clickableOverlayEnabled}
                aria-label={locale.t('settings.autocomplete.clickable_overlay')}
                title={locale.t('settings.autocomplete.clickable_overlay')}
              >
                <span class="absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform {autocomplete.clickableOverlayEnabled ? 'translate-x-5' : ''}"></span>
              </button>
            </label>

            <label class="flex items-center justify-between gap-3 cursor-pointer">
              <div>
                <p class="text-sm text-neutral-200">{locale.t('settings.autocomplete.spellcheck')}</p>
                <p class="text-[11px] text-neutral-500 mt-0.5">{locale.t('settings.autocomplete.spellcheck_desc')}</p>
              </div>
              <button
                class="relative w-10 h-5 rounded-full transition-colors shrink-0 {autocomplete.spellcheckEnabled ? 'bg-indigo-600' : 'bg-neutral-700'}"
                onclick={() => { autocomplete.spellcheckEnabled = !autocomplete.spellcheckEnabled; autocomplete.saveSettings(); }}
                role="switch"
                aria-checked={autocomplete.spellcheckEnabled}
                aria-label={locale.t('settings.autocomplete.spellcheck')}
                title={locale.t('settings.autocomplete.spellcheck')}
              >
                <span class="absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform {autocomplete.spellcheckEnabled ? 'translate-x-5' : ''}"></span>
              </button>
            </label>

            <label class="flex items-center justify-between gap-3 cursor-pointer">
              <div>
                <p class="text-sm text-neutral-200">{locale.t('settings.autocomplete.lora_keywords')}</p>
                <p class="text-[11px] text-neutral-500 mt-0.5">{locale.t('settings.autocomplete.lora_keywords_desc')}</p>
              </div>
              <button
                class="relative w-10 h-5 rounded-full transition-colors shrink-0 {autocomplete.loraKeywordsEnabled ? 'bg-indigo-600' : 'bg-neutral-700'}"
                onclick={() => { autocomplete.loraKeywordsEnabled = !autocomplete.loraKeywordsEnabled; autocomplete.saveSettings(); }}
                role="switch"
                aria-checked={autocomplete.loraKeywordsEnabled}
                aria-label={locale.t('settings.autocomplete.lora_keywords')}
                title={locale.t('settings.autocomplete.lora_keywords')}
              >
                <span class="absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform {autocomplete.loraKeywordsEnabled ? 'translate-x-5' : ''}"></span>
              </button>
            </label>

            {#if isAdmin}
            <!-- Current source -->
            <div>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.autocomplete.tag_source')}</label>
              <div class="flex items-center gap-2 text-sm text-neutral-300">
                {#if autocomplete.sourceMode === "builtin"}
                  <span class="inline-block w-2 h-2 rounded-full bg-indigo-400"></span>
                  {locale.t('settings.autocomplete.source_builtin')} ({locale.formatInteger(autocomplete.tags.length)} {locale.t('settings.autocomplete.tags_count')})
                {:else if autocomplete.sourceMode === "url"}
                  <span class="inline-block w-2 h-2 rounded-full bg-green-400"></span>
                  URL: <span class="text-neutral-400 truncate max-w-xs">{autocomplete.sourceUrl}</span>
                  ({locale.formatInteger(autocomplete.tags.length)} tags)
                {:else if autocomplete.sourceMode === "file"}
                  <span class="inline-block w-2 h-2 rounded-full bg-green-400"></span>
                  File: {autocomplete.sourceFileName}
                  ({locale.formatInteger(autocomplete.tags.length)} tags)
                {/if}
              </div>
            </div>

            <!-- Load from URL -->
            <div>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.autocomplete.load_url')}</label>
              <div class="flex gap-2">
                <input
                  type="text"
                  bind:value={tagUrlInput}
                  placeholder={locale.t('settings.autocomplete.url_placeholder')}
                  class="flex-1 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                />
                <button
                  class="px-3 py-2 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-sm transition-colors disabled:opacity-50"
                  disabled={!tagUrlInput.trim() || autocomplete.loading}
                  onclick={() => autocomplete.loadFromUrl(tagUrlInput.trim())}
                >
                  {autocomplete.loading ? locale.t('settings.autocomplete.fetching') : locale.t('settings.autocomplete.fetch')}
                </button>
              </div>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.autocomplete.format_hint')}</p>
            </div>

            <!-- Upload file -->
            <div>
              <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.autocomplete.upload_file')}</label>
              <label
                class="inline-flex items-center gap-2 px-3 py-2 bg-neutral-800 border border-neutral-700 rounded-lg text-sm text-neutral-300 hover:border-indigo-500 transition-colors cursor-pointer"
              >
                <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" y1="3" x2="12" y2="15"/></svg>
                {tagFileLoading ? locale.t('settings.autocomplete.reading_file') : locale.t('settings.autocomplete.choose_file')}
                <input
                  type="file"
                  accept=".json,.csv,.txt"
                  class="hidden"
                  onchange={async (e) => {
                    const input = e.target as HTMLInputElement;
                    const file = input.files?.[0];
                    if (!file) return;
                    tagFileLoading = true;
                    try {
                      const text = await file.text();
                      await autocomplete.loadFromFile(text, file.name);
                    } finally {
                      tagFileLoading = false;
                      input.value = "";
                    }
                  }}
                />
              </label>
            </div>

            <!-- Reset to built-in -->
            {#if autocomplete.sourceMode !== "builtin"}
            <button
              class="text-xs text-neutral-400 hover:text-neutral-200 underline transition-colors"
              onclick={() => autocomplete.resetToBuiltin()}
            >
              {locale.t('settings.autocomplete.reset_builtin')}
            </button>
            {/if}

            <!-- Error -->
            {#if autocomplete.error}
              <div class="px-3 py-2 bg-red-900/30 border border-red-800/50 rounded-lg text-red-200 text-xs">
                {autocomplete.error}
              </div>
            {/if}
            {/if}

            <!-- Max results -->
            <div>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                {locale.t('settings.autocomplete.max_suggestions')}
                <span class="text-neutral-300">{autocomplete.maxResults}</span>
              </label>
              <input
                type="range"
                value={autocomplete.maxResults}
                oninput={(e) => { autocomplete.setMaxResults(parseInt((e.target as HTMLInputElement).value)); }}
                min="3"
                max="30"
                step="1"
                class="w-full accent-indigo-500"
              />
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.autocomplete.results_hint')}</p>
            </div>

            <!-- Undo/redo hint -->
            <div class="px-3 py-2 bg-neutral-800/50 border border-neutral-700/50 rounded-lg text-[10px] text-neutral-500">
              {locale.t('settings.autocomplete.undo_redo_tip')}
            </div>
          </div>
        </section>
        {/if}

        <!-- Interrogator -->
        {#if activeCategory === "interrogator"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            <span class="flex items-center gap-2">
              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 text-amber-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><line x1="12" y1="17" x2="12.01" y2="17"/></svg>
              {locale.t('settings.interrogator.title')}
            </span>
          </div>

          <div class="px-5 pb-5 space-y-4">
            <!-- Guarded on a loaded list: binding a <select> with no options
                 would clear the selected id before the registry arrives. -->
            {#if interrogatorModels.length > 0}
            <div>
              <label class="block text-xs text-neutral-400 mb-1" for="interrogator-model-select">{locale.t('settings.interrogator.model')}</label>
              <select
                id="interrogator-model-select"
                bind:value={config.interrogator_model}
                onchange={() => { autoSave(); }}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
              >
                {#each ["wdtagger", "animetimm", "camie", "oppaioracle", "custom"] as grp (grp)}
                  {@const grpModels = interrogatorModels.filter((m) => !m.is_artist_detector && m.group === grp)}
                  {#if grpModels.length > 0}
                    <optgroup label={locale.t(`tagger.groups.${grp}`)}>
                      {#each grpModels as m (m.id)}
                        <option value={m.id}>
                          {m.label}{m.is_custom ? ' ' + locale.t('settings.interrogator.custom_tag') : ' (' + locale.formatBytes(m.size_bytes) + (m.requires_python ? ', PyTorch' : '') + ')'}
                        </option>
                      {/each}
                    </optgroup>
                  {/if}
                {/each}
              </select>
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.interrogator.model_desc')}</p>
            </div>
            {/if}

            {#if interrogatorModels.some((m) => m.downloaded && !m.is_custom)}
            <div class="space-y-1.5">
              <p class="text-[10px] text-neutral-500">{locale.t('settings.interrogator.downloaded_title')}</p>
              {#each interrogatorModels.filter((m) => m.downloaded && !m.is_custom) as m (m.id)}
                <div class="flex items-center justify-between gap-2 px-3 py-2 bg-neutral-800/50 border border-neutral-700/50 rounded-lg">
                  <span class="text-xs text-neutral-300 truncate">
                    {m.label}
                    <span class="text-neutral-500">{locale.formatBytes(m.size_bytes)}</span>
                  </span>
                  <button
                    class="shrink-0 text-[10px] px-2 py-1 rounded border border-red-900/60 text-red-400 hover:bg-red-950/40 disabled:opacity-50 disabled:cursor-not-allowed transition-colors cursor-pointer"
                    disabled={deletingInterrogatorModel === m.id}
                    onclick={() => { void removeInterrogatorModel(m.id); }}
                  >
                    {deletingInterrogatorModel === m.id ? locale.t('settings.interrogator.deleting') : locale.t('settings.interrogator.delete')}
                  </button>
                </div>
              {/each}
              <p class="text-[10px] text-neutral-600">{locale.t('settings.interrogator.delete_hint')}</p>
            </div>
            {/if}

            {#if interrogatorModels.some((m) => m.is_custom)}
            <div class="space-y-1.5">
              <p class="text-[10px] text-neutral-500">{locale.t('settings.interrogator.custom_models_title')}</p>
              {#each interrogatorModels.filter((m) => m.is_custom) as m (m.id)}
                <div class="flex items-center justify-between gap-2 px-3 py-2 bg-neutral-800/50 border border-neutral-700/50 rounded-lg">
                  <span class="text-xs text-neutral-300 truncate">{m.label}</span>
                  <button
                    class="shrink-0 text-[10px] px-2 py-1 rounded border border-neutral-700 text-neutral-400 hover:bg-neutral-700/40 disabled:opacity-50 disabled:cursor-not-allowed transition-colors cursor-pointer"
                    disabled={deletingInterrogatorModel === m.id}
                    onclick={() => { void removeCustomModel(m.id); }}
                  >
                    {deletingInterrogatorModel === m.id ? locale.t('settings.interrogator.removing') : locale.t('settings.interrogator.remove')}
                  </button>
                </div>
              {/each}
            </div>
            {/if}

            <!-- Add custom tagger folder -->
            <div class="space-y-1.5">
              <p class="text-[10px] text-neutral-500">{locale.t('settings.interrogator.add_custom_desc')}</p>
              {#if isTauri}
                <button
                  class="text-xs px-3 py-1.5 rounded-lg border border-neutral-700 text-neutral-300 hover:bg-neutral-800 disabled:opacity-50 disabled:cursor-not-allowed transition-colors cursor-pointer"
                  disabled={addingCustomModel}
                  onclick={() => { void addCustomModelFromDialog(); }}
                >
                  {addingCustomModel ? locale.t('settings.interrogator.adding') : locale.t('settings.interrogator.add_custom')}
                </button>
              {:else}
                <div class="flex gap-2">
                  <input
                    type="text"
                    bind:value={customModelPathInput}
                    placeholder={locale.t('settings.interrogator.custom_path_placeholder')}
                    class="flex-1 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
                  />
                  <button
                    class="shrink-0 text-xs px-3 py-1.5 rounded-lg border border-neutral-700 text-neutral-300 hover:bg-neutral-800 disabled:opacity-50 disabled:cursor-not-allowed transition-colors cursor-pointer"
                    disabled={addingCustomModel || !customModelPathInput.trim()}
                    onclick={() => { void addCustomModelFromPath(); }}
                  >
                    {addingCustomModel ? locale.t('settings.interrogator.adding') : locale.t('settings.interrogator.add_custom')}
                  </button>
                </div>
              {/if}
              {#if addCustomModelError}
                <p class="text-[10px] text-red-400 break-words">{addCustomModelError}</p>
              {/if}
            </div>

            <p class="text-[10px] text-neutral-500">
              {locale.t('settings.interrogator.thresholds_desc')}
            </p>

            <div>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                {locale.t('settings.interrogator.general_threshold')}
                <span class="text-neutral-300">{locale.formatDecimal(config.interrogator_general_threshold, 2)}</span>
              </label>
              <input
                type="range"
                bind:value={config.interrogator_general_threshold}
                onchange={() => { autoSave(); }}
                min="0.05"
                max="0.95"
                step="0.05"
                class="w-full accent-indigo-500"
              />
              <div class="flex justify-between text-[10px] text-neutral-600 mt-0.5">
                <span>{locale.t('settings.interrogator.more_tags')}</span>
                <span>{locale.t('settings.interrogator.fewer_tags')}</span>
              </div>
            </div>

            <div>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                {locale.t('settings.interrogator.character_threshold')}
                <span class="text-neutral-300">{locale.formatDecimal(config.interrogator_character_threshold, 2)}</span>
              </label>
              <input
                type="range"
                bind:value={config.interrogator_character_threshold}
                onchange={() => { autoSave(); }}
                min="0.05"
                max="0.95"
                step="0.05"
                class="w-full accent-indigo-500"
              />
              <div class="flex justify-between text-[10px] text-neutral-600 mt-0.5">
                <span>{locale.t('settings.interrogator.more_tags')}</span>
                <span>{locale.t('settings.interrogator.fewer_tags')}</span>
              </div>
            </div>

            <div class="flex items-center justify-between gap-3 pt-2 border-t border-neutral-800">
              <div>
                <label class="text-xs text-neutral-300 font-medium" for="interrogator-detect-artists">{locale.t('settings.interrogator.detect_artists')}</label>
                <p class="text-[10px] text-neutral-500 mt-0.5">
                  {locale.t('settings.interrogator.detect_artists_desc', { size: locale.formatBytes(interrogatorModels.find((m) => m.is_artist_detector)?.size_bytes ?? 169_079_820) })}
                </p>
              </div>
              <label class="relative inline-flex items-center cursor-pointer shrink-0">
                <input
                  id="interrogator-detect-artists"
                  type="checkbox"
                  bind:checked={config.interrogator_detect_artists}
                  onchange={() => { autoSave(); }}
                  class="sr-only peer"
                />
                <div class="w-9 h-5 bg-neutral-700 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-0.5 after:left-0.5 after:bg-white after:border-neutral-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-indigo-600"></div>
              </label>
            </div>

            {#if config.interrogator_detect_artists}
            <div>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                {locale.t('settings.interrogator.artist_threshold')}
                <span class="text-neutral-300">{locale.formatDecimal(config.interrogator_artist_threshold, 2)}</span>
              </label>
              <input
                type="range"
                bind:value={config.interrogator_artist_threshold}
                onchange={() => { autoSave(); }}
                min="0.01"
                max="0.9"
                step="0.01"
                class="w-full accent-indigo-500"
              />
              <div class="flex justify-between text-[10px] text-neutral-600 mt-0.5">
                <span>{locale.t('settings.interrogator.more_tags')}</span>
                <span>{locale.t('settings.interrogator.fewer_tags')}</span>
              </div>
            </div>
            {/if}

            <div class="flex items-center justify-between gap-3 pt-2 border-t border-neutral-800">
              <div>
                <label class="text-xs text-neutral-300 font-medium" for="interrogator-detect-characters">{locale.t('settings.interrogator.detect_characters')}</label>
                <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.interrogator.detect_characters_desc')}</p>
                {#if config.interrogator_detect_characters && !promptAssistant.isAvailable}
                  <p class="text-[10px] text-amber-400 mt-1">
                    {locale.t('settings.interrogator.detect_characters_needs_llm')}
                    <button type="button" onclick={() => { promptAssistant.setupModalOpen = true; }} class="underline hover:text-amber-300">{locale.t('generation.interrogate.set_up_assistant')}</button>
                  </p>
                {/if}
              </div>
              <label class="relative inline-flex items-center cursor-pointer shrink-0">
                <input
                  id="interrogator-detect-characters"
                  type="checkbox"
                  bind:checked={config.interrogator_detect_characters}
                  onchange={() => { autoSave(); }}
                  class="sr-only peer"
                />
                <div class="w-9 h-5 bg-neutral-700 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-0.5 after:left-0.5 after:bg-white after:border-neutral-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-indigo-600"></div>
              </label>
            </div>
          </div>
        </section>
        {/if}

        <!-- Prompt Assistant -->
        {#if canManageServer && activeCategory === "prompt_assistant"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            <span class="flex items-center gap-2">
              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 text-violet-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m12 3-1.912 5.813a2 2 0 0 1-1.275 1.275L3 12l5.813 1.912a2 2 0 0 1 1.275 1.275L12 21l1.912-5.813a2 2 0 0 1 1.275-1.275L21 12l-5.813-1.912a2 2 0 0 1-1.275-1.275L12 3Z"/></svg>
              {locale.t('settings.prompt_assistant.title')}
            </span>
          </div>

          <div class="px-5 pb-5 space-y-4">
            <p class="text-[10px] text-neutral-500">
              {locale.t('settings.prompt_assistant.desc')}
            </p>

            <div class="text-sm text-neutral-300">
              {#if promptAssistant.status && promptAssistant.status.installed_models.length > 0}
                {locale.t('settings.prompt_assistant.installed_label')}: {promptAssistant.status.installed_models.join(", ")}
              {:else}
                {locale.t('settings.prompt_assistant.none_installed')}
              {/if}
            </div>

            <div class="flex flex-wrap gap-2">
              <button
                type="button"
                class="rounded-lg border border-indigo-500/50 bg-indigo-500/10 px-3 py-1 text-sm text-indigo-300 hover:bg-indigo-500/20 cursor-pointer"
                onclick={() => promptAssistant.openSetupModal("choose", () => { void syncPromptAssistantConfig(); })}
              >
                {locale.t('prompt_assistant.easy_setup_button')}
              </button>
              <button
                type="button"
                class="rounded-lg border border-neutral-600 px-3 py-1 text-sm text-neutral-200 hover:bg-neutral-800 cursor-pointer"
                onclick={() => promptAssistant.openSetupModal("local", () => { void syncPromptAssistantConfig(); })}
              >
                {locale.t('settings.prompt_assistant.manage_models')}
              </button>
              {#each promptAssistant.status?.installed_models ?? [] as id}
                <button
                  class="rounded-lg border border-red-700 px-3 py-1 text-sm text-red-300 hover:bg-red-900/30 cursor-pointer"
                  onclick={async () => {
                    await promptAssistant.deleteModel(id);
                    void syncPromptAssistantConfig();
                  }}
                >
                  {locale.t('settings.prompt_assistant.delete')} {id}
                </button>
              {/each}
              <button
                class="rounded-lg border border-neutral-600 px-3 py-1 text-sm text-neutral-200 hover:bg-neutral-800 cursor-pointer"
                onclick={() => promptAssistant.unload()}
              >
                {locale.t('settings.prompt_assistant.unload_now')}
              </button>
            </div>

            <div>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                {locale.t('settings.prompt_assistant.idle_timeout')}
                <span class="text-neutral-300">{config.prompt_assistant_idle_timeout_secs}s</span>
              </label>
              <input
                type="range"
                bind:value={config.prompt_assistant_idle_timeout_secs}
                onchange={() => { autoSave(); }}
                min="30"
                max="600"
                step="30"
                class="w-full accent-indigo-500"
              />
            </div>

            <div class="space-y-3 pt-1 border-t border-neutral-800/80">
              <div>
                <label for="llm-model-tier" class="text-xs text-neutral-400 flex items-center gap-1 mb-1">
                  {locale.t('settings.prompt_assistant.model_tier')}
                  <InfoTip text={locale.t('settings.prompt_assistant.model_tier_tip')} />
                </label>
                <select
                  id="llm-model-tier"
                  value={config.llm_model_tier || 'auto'}
                  onchange={(e) => {
                    if (!config) return;
                    config.llm_model_tier = e.currentTarget.value;
                    void autoSave().then(() => promptAssistant.refreshStatus());
                  }}
                  class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
                >
                  <option value="auto">
                    {locale.t('settings.prompt_assistant.model_tier_auto', {
                      resolved: locale.t(`settings.prompt_assistant.model_tier_${resolvedModelTier}_short`),
                    })}
                  </option>
                  <option value="compact">{locale.t('settings.prompt_assistant.model_tier_compact')}</option>
                  <option value="standard">{locale.t('settings.prompt_assistant.model_tier_standard')}</option>
                  <option value="full">{locale.t('settings.prompt_assistant.model_tier_full')}</option>
                </select>
              </div>

              <label for="llm-online-rag" class="flex items-center justify-between gap-3 cursor-pointer">
                <span class="text-xs text-neutral-300 flex items-center gap-1">
                  {locale.t('settings.prompt_assistant.online_rag')}
                  <InfoTip text={locale.t('settings.prompt_assistant.online_rag_tip')} />
                </span>
                <input
                  id="llm-online-rag"
                  type="checkbox"
                  checked={!!config.llm_online_rag_enabled}
                  onchange={(e) => {
                    if (!config) return;
                    config.llm_online_rag_enabled = e.currentTarget.checked;
                    void autoSave().then(() => promptAssistant.refreshStatus());
                  }}
                  class="accent-indigo-500 w-4 h-4 shrink-0"
                />
              </label>
            </div>

            <!-- External LLM provider (#389). Its own component: every field
                 but the enable toggle is written by a dedicated Rust command,
                 not by this page's full-config autosave. -->
            <LlmProviderPanel
              bind:enabled={config.llm_external_enabled}
              bind:fallbackLocal={config.llm_fallback_local}
              bind:reasoningEffort={config.llm_reasoning_effort}
              {autoSave}
              onstate={onProviderState}
            />
          </div>
        </section>
        {/if}

        <!-- CivitAI (admin / moderator) -->
        {#if isAdmin && activeCategory === "mcp"}
          <McpServerPanel />
        {/if}

        {#if isAdmin && activeCategory === "extension"}
          <ExtensionBridgePanel />
        {/if}

        {#if canManageServer && activeCategory === "civitai"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            <span class="flex items-center gap-2">
              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 text-blue-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>
              {locale.t('settings.civitai.title')}
            </span>
          </div>

          <div class="px-5 pb-5 space-y-3">
            <p class="text-[10px] text-neutral-500">{locale.t('settings.civitai.api_key_desc')}</p>
            <div>
              <label class="text-xs text-neutral-400 block mb-1">{locale.t('settings.civitai.api_key')}</label>
              <input
                type={civitaiEnvMode ? "text" : "password"}
                autocomplete="off"
                spellcheck="false"
                value={civitaiEnvMode
                  ? (isEnvRef(config.civitai_api_key) ? (config.civitai_api_key ?? "").trim().slice(4) : "")
                  : (isEnvRef(config.civitai_api_key) ? "" : config.civitai_api_key ?? "")}
                oninput={(e) => {
                  if (config) {
                    const v = toStoredKey((e.target as HTMLInputElement).value, civitaiEnvMode);
                    config.civitai_api_key = v || null;
                  }
                }}
                onchange={async () => { await autoSave(); void keyEnv.refresh(); }}
                placeholder={civitaiEnvMode
                  ? locale.t('settings.key_env.placeholder')
                  : config.civitai_api_key_configured && !config.civitai_api_key
                    ? locale.t('settings.civitai.api_key_saved_placeholder')
                    : locale.t('settings.civitai.api_key_placeholder')}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors font-mono"
              />
              {#if isAdmin}
                <KeyEnvToggle
                  field="civitai"
                  bind:envMode={() => civitaiEnvMode, (v) => { civitaiEnvChoice = v; }}
                />
              {/if}
              <p class="text-[10px] text-neutral-500 mt-1">{locale.t('settings.civitai.api_key_link')}</p>
            </div>
            <div>
              <label class="text-xs text-neutral-400 flex items-center gap-1 mb-1" for="civitai-proxy-input">
                {locale.t('settings.civitai.proxy')}
                <InfoTip text={locale.t('settings.civitai.proxy_desc')} />
              </label>
              <input
                id="civitai-proxy-input"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={config.civitai_proxy}
                onchange={() => { if (!civitaiProxyInvalid) void autoSave(); }}
                placeholder={config.civitai_proxy_configured && !config.civitai_proxy
                  ? locale.t('settings.civitai.proxy_saved_placeholder')
                  : locale.t('settings.civitai.proxy_placeholder')}
                class="w-full bg-neutral-800 border rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none transition-colors font-mono {civitaiProxyInvalid ? 'border-red-500 focus:border-red-400' : 'border-neutral-700 focus:border-indigo-500'}"
              />
              {#if civitaiProxyInvalid}
                <span class="text-[11px] text-red-400 mt-1 block">{locale.t('settings.civitai.proxy_invalid')}</span>
              {/if}
            </div>
          </div>
        </section>
        {/if}

        <!-- Hugging Face (admin / moderator) -->
        {#if canManageServer && activeCategory === "huggingface"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            <span class="flex items-center gap-2">
              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 text-amber-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z"/></svg>
              {locale.t('settings.huggingface.title')}
            </span>
          </div>

          <div class="px-5 pb-5 space-y-3">
            <div>
              <label class="text-xs text-neutral-400 flex items-center gap-1 mb-1" for="hf-token-settings">
                {locale.t('settings.huggingface.token')}
                <InfoTip text={locale.t('settings.huggingface.token_tip')} />
              </label>
              <div class="flex gap-2">
                <input
                  id="hf-token-settings"
                  type={hfEnvMode ? "text" : "password"}
                  autocomplete="off"
                  spellcheck="false"
                  bind:value={hfTokenInput}
                  placeholder={hfEnvMode
                    ? locale.t('settings.key_env.placeholder')
                    : config.hf_token_configured
                      ? locale.t('settings.huggingface.token_set')
                      : locale.t('settings.huggingface.token_placeholder')}
                  class="flex-1 min-w-0 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors font-mono"
                />
                <button
                  class="shrink-0 px-3 py-2 rounded-lg text-sm bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 disabled:cursor-not-allowed text-white transition-colors"
                  disabled={hfTokenSaving || hfTokenInput.trim() === ''}
                  onclick={() => { void saveHfToken(false); }}
                >
                  {locale.t('settings.huggingface.save_token')}
                </button>
                {#if config.hf_token_configured}
                  <button
                    class="shrink-0 px-3 py-2 rounded-lg text-sm bg-neutral-800 hover:bg-neutral-700 disabled:opacity-40 disabled:cursor-not-allowed text-neutral-300 transition-colors"
                    disabled={hfTokenSaving}
                    onclick={() => { void saveHfToken(true); }}
                  >
                    {locale.t('settings.huggingface.clear_token')}
                  </button>
                {/if}
              </div>
              {#if hfTokenError}
                <span class="block text-[10px] text-red-400 mt-1">{hfTokenError}</span>
              {:else if hfTokenSaved || (config.hf_token_configured && !keyEnv.ref('hf'))}
                <span class="block text-[10px] text-emerald-400 mt-1">{locale.t('settings.huggingface.token_set_hint')}</span>
              {/if}
              {#if isAdmin}
                <KeyEnvToggle field="hf" bind:envMode={hfEnvMode} />
              {/if}
              <a
                href="https://huggingface.co/settings/tokens"
                target="_blank"
                rel="noreferrer"
                class="inline-block text-[10px] text-neutral-500 hover:text-neutral-300 underline mt-1"
              >
                {locale.t('settings.huggingface.token_link')}
              </a>
            </div>
          </div>
        </section>
        {/if}

        <!-- NovelAI (per-account key) -->
        {#if activeCategory === "novelai"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            <span class="flex items-center gap-2">
              <svg xmlns="http://www.w3.org/2000/svg" class="w-4 h-4 text-teal-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 10h-1.26A8 8 0 1 0 9 20h9a5 5 0 0 0 0-10z"/></svg>
              {locale.t('settings.novelai.title')}
            </span>
          </div>

          <div class="px-5 pb-5 space-y-3">
            <p class="text-[10px] text-neutral-500">{locale.t(isAdmin ? 'settings.novelai.api_key_desc' : 'settings.novelai.account_key_desc')}</p>
            <div>
              <label class="text-xs text-neutral-400 block mb-1" for="novelai-api-key">{locale.t('settings.novelai.api_key')}</label>
              <div class="flex gap-2">
                <input
                  id="novelai-api-key"
                  type={novelaiEnvMode ? "text" : "password"}
                  autocomplete="off"
                  spellcheck="false"
                  bind:value={novelaiKeyInput}
                  placeholder={novelaiEnvMode
                    ? locale.t('settings.key_env.placeholder')
                    : novelai.apiKeyConfigured ? locale.t('settings.novelai.api_key_set') : locale.t('settings.novelai.api_key_placeholder')}
                  class="flex-1 min-w-0 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors font-mono"
                />
                <button
                  class="shrink-0 px-3 py-2 rounded-lg text-sm bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 disabled:cursor-not-allowed text-white transition-colors"
                  disabled={novelaiKeySaving || novelaiKeyInput.trim() === ''}
                  onclick={() => { void saveNovelaiKey(); }}
                >
                  {locale.t('settings.novelai.save_key')}
                </button>
                {#if novelai.apiKeyConfigured}
                  <button
                    class="shrink-0 px-3 py-2 rounded-lg text-sm bg-neutral-800 hover:bg-neutral-700 disabled:opacity-40 disabled:cursor-not-allowed text-neutral-300 transition-colors"
                    disabled={novelaiKeySaving}
                    onclick={() => { novelaiKeyInput = ''; void saveNovelaiKey(); }}
                  >
                    {locale.t('settings.novelai.clear_key')}
                  </button>
                {/if}
              </div>
              {#if novelaiKeyError}
                <p class="text-[10px] text-red-400 mt-1">{novelaiKeyError}</p>
              {:else if novelai.apiKeyConfigured && !keyEnv.ref('novelai')}
                <p class="text-[10px] text-emerald-400 mt-1">{locale.t('settings.novelai.api_key_set_hint')}</p>
              {/if}
              {#if isAdmin}
                <KeyEnvToggle field="novelai" bind:envMode={novelaiEnvMode} />
              {/if}
              <p class="text-[10px] text-neutral-500 mt-1">{locale.t('settings.novelai.api_key_link')}</p>
            </div>

            {#if isAdmin}
              <NovelAiSavedKeys />
            {/if}

            {#if novelai.apiKeyConfigured}
              <div class="border-t border-neutral-800 pt-3 space-y-2">
                <div class="flex items-center justify-between gap-2">
                  <span class="text-xs text-neutral-400">{locale.t('settings.novelai.account')}</span>
                  <button
                    class="px-2 py-1 rounded-lg text-[10px] bg-neutral-800 hover:bg-neutral-700 disabled:opacity-40 disabled:cursor-not-allowed text-neutral-300 transition-colors"
                    disabled={novelai.subscriptionLoading}
                    onclick={() => { void novelai.refreshSubscription(); }}
                  >
                    {locale.t('settings.novelai.refresh_account')}
                  </button>
                </div>

                {#if novelai.subscriptionError}
                  <p class="text-[10px] text-red-400">{novelai.subscriptionError}</p>
                {:else if novelai.subscriptionLoading && !novelai.subscription}
                  <p class="text-[10px] text-neutral-500">{locale.t('settings.novelai.account_loading')}</p>
                {:else if novelai.subscription}
                  <div class="flex items-center justify-between gap-2 text-xs">
                    <span class="text-neutral-400">{locale.t('settings.novelai.anlas')}</span>
                    <span class="text-neutral-200 font-mono">{novelai.anlas.toLocaleString()}</span>
                  </div>
                  <p class="text-[10px] {novelai.isOpus ? 'text-emerald-400' : 'text-neutral-500'}">
                    {novelai.isOpus
                      ? locale.t('settings.novelai.opus_active')
                      : locale.t('settings.novelai.opus_inactive')}
                  </p>
                  {#if novelai.paidThrough}
                    <p class="text-[10px] text-neutral-400">
                      {locale.t('settings.novelai.paid_through', {
                        date: novelai.paidThrough.toLocaleDateString(locale.current, { year: 'numeric', month: 'short', day: 'numeric' }),
                        days: String(novelai.daysPaidThrough ?? 0),
                      })}
                    </p>
                  {/if}

                  {#if novelai.opusAllowance}
                    {@const allowance = novelai.opusAllowance}
                    <div class="space-y-1 pt-1">
                      <span class="text-[10px] text-neutral-400 block">{locale.t('settings.novelai.allowance_title')}</span>
                      <div class="h-1.5 w-full rounded-full bg-neutral-800 overflow-hidden">
                        <div
                          class="h-full rounded-full transition-all {allowance.isLow ? 'bg-amber-500' : allowance.isBonus ? 'bg-emerald-500' : 'bg-teal-500'}"
                          style="width: {allowance.barPercent}%"
                        ></div>
                      </div>
                      <p class="text-[10px] {allowance.isLow ? 'text-amber-400' : 'text-neutral-400'}">
                        {locale.t('settings.novelai.allowance_remaining', {
                          percent: allowance.percent,
                          images: allowance.approxImages.toLocaleString(),
                        })}
                      </p>
                      {#if allowance.isEmpty}
                        <p class="text-[10px] text-amber-400">{locale.t('settings.novelai.allowance_empty')}</p>
                      {/if}
                      {#if allowance.refillPercentPerDay > 0}
                        <p class="text-[10px] text-neutral-500">
                          {locale.t('settings.novelai.allowance_refill', {
                            percent: allowance.refillPercentPerDay,
                            images: allowance.refillImagesPerDay.toLocaleString(),
                          })}
                        </p>
                      {/if}
                    </div>
                  {/if}
                {/if}
              </div>

              <label class="flex items-start gap-3 cursor-pointer select-none border-t border-neutral-800 pt-3">
                <input
                  type="checkbox"
                  class="w-4 h-4 mt-0.5 rounded accent-teal-500"
                  bind:checked={generation.showNovelaiUsage}
                  onchange={() => generation.saveSettings()}
                />
                <div>
                  <p class="text-xs font-medium text-neutral-200">{locale.t('settings.novelai.show_usage')}</p>
                  <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.novelai.show_usage_desc')}</p>
                </div>
              </label>
            {/if}
          </div>
        </section>
        {/if}

        <!-- Cloud voice and video (per-account keys) -->
        {#if activeCategory === "cloud"}
          <CloudProvidersPanel isOwner={isAdmin} />
        {/if}

        <!-- Legacy password encryption upgrade (browser mode) -->
        {#if activeCategory === "account" && isBrowserMode && usesLegacyPassword}
        <section class="bg-neutral-900 rounded-xl border border-amber-800/50 overflow-hidden mb-4">
          <div class="p-5 space-y-3">
            <h3 class="text-sm font-medium text-amber-200">{locale.t('auth.legacy_password_migration_title')}</h3>
            <p class="text-xs text-neutral-400">
              {locale.t('auth.legacy_password_migration_desc', {
                deadline: formatLegacyDeadline(legacyPasswordDeadline),
              })}
            </p>
            {#if legacyPasswordExpired}
              <p class="text-xs text-red-400">{locale.t('auth.legacy_password_expired')}</p>
            {/if}
            <p class="text-[10px] text-neutral-500">{locale.t('auth.upgrade_password_encryption_desc')}</p>
            <input
              type="password"
              bind:value={upgradePass}
              placeholder={locale.t('settings.lan.current_password')}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-amber-500 transition-colors"
              onkeydown={(e) => { if (e.key === "Enter") upgradePasswordEncryption(); }}
            />
            {#if upgradeError}
              <p class="text-xs text-red-400">{upgradeError}</p>
            {/if}
            {#if upgradeSuccess}
              <p class="text-xs text-green-400">{locale.t('auth.upgrade_password_success')}</p>
            {/if}
            <button
              class="w-full py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer border border-amber-700/60 {upgradeBusy ? 'bg-neutral-800 text-neutral-500' : 'bg-amber-600/20 hover:bg-amber-600/30 text-amber-200'}"
              disabled={upgradeBusy}
              onclick={upgradePasswordEncryption}
            >
              {upgradeBusy ? locale.t('common.saving') : locale.t('auth.upgrade_password_encryption')}
            </button>
          </div>
        </section>
        {/if}

        <!-- Account / Change Password (browser mode non-admin users) -->
        {#if activeCategory === "account" && isBrowserMode && !isAdmin}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="p-5 space-y-3">
            <h3 class="text-sm font-medium text-neutral-200">{locale.t('settings.account')}</h3>
            <button
              class="w-full py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer bg-neutral-800 hover:bg-neutral-700 text-neutral-300 border border-neutral-700"
              onclick={() => {
                showChangePasswordForm = !showChangePasswordForm;
                cpError = null;
                cpSuccess = false;
              }}
            >
              {showChangePasswordForm ? locale.t('common.cancel') : locale.t('auth.change_password')}
            </button>
            {#if showChangePasswordForm}
            <div class="space-y-2">
              <input
                type="password"
                bind:value={cpCurrentPass}
                placeholder={locale.t('settings.lan.current_password')}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
              />
              <input
                type="password"
                bind:value={cpNewPass1}
                placeholder={locale.t('auth.new_password_placeholder')}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
              />
              <input
                type="password"
                bind:value={cpNewPass2}
                placeholder={locale.t('auth.confirm_password_placeholder')}
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
                onkeydown={(e) => { if (e.key === "Enter") changeOwnPassword(); }}
              />
              {#if cpError}
                <p class="text-xs text-red-400">{cpError}</p>
              {/if}
              {#if cpSuccess}
                <p class="text-xs text-green-400">{locale.t('settings.lan.password_changed')}</p>
              {/if}
              <button
                class="w-full py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer {cpBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
                disabled={cpBusy}
                onclick={changeOwnPassword}
              >
                {cpBusy ? locale.t('common.saving') : locale.t('auth.confirm_change')}
              </button>
            </div>
            {/if}
            <hr class="border-neutral-800" />
            <button
              class="w-full py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer bg-red-600/20 hover:bg-red-600/40 text-red-300 border border-red-800/50"
              onclick={async () => {
                try { await fetch("/internal-api/_auth/logout", { method: "POST", headers: authHeaders() }); } catch (e) { console.warn("Logout request failed:", e); }
                clearAuthToken();
                window.location.reload();
              }}
            >
              {locale.t('settings.account.logout')}
            </button>
          </div>
        </section>
        {/if}

        <!-- About & Updates -->
        {#if activeCategory === "about"}
        <section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between p-5 text-sm font-medium text-neutral-200">
            {locale.t('settings.about.title')}
          </div>

          <div class="px-5 pb-5 space-y-4">
            <div class="flex items-center justify-between gap-3">
              <div>
                <p class="text-sm text-neutral-200">{locale.t("app.brand_name")}</p>
                <p class="text-xs text-neutral-500">{locale.t('settings.about.version')} {appVersion}</p>
              </div>
              <div class="flex items-center gap-2">
                <button
                  onclick={() => whatsNew.openManual()}
                  class="px-3 py-1.5 text-xs bg-neutral-800 hover:bg-neutral-700 text-neutral-300 rounded-lg border border-neutral-700 transition-colors cursor-pointer"
                >
                  {locale.t('settings.about.whats_new_button')}
                </button>
                <button
                  onclick={() => (showAboutModal = true)}
                  class="px-3 py-1.5 text-xs bg-neutral-800 hover:bg-neutral-700 text-neutral-300 rounded-lg border border-neutral-700 transition-colors cursor-pointer"
                >
                  {locale.t('settings.about.about_button')}
                </button>
              </div>
            </div>

            <!-- What's New -->
            <details class="rounded-lg border border-neutral-800 bg-neutral-950 overflow-hidden" ontoggle={(e) => { if ((e.target as HTMLDetailsElement).open) loadReleaseNotes(); }}>
              <summary class="px-3 py-2 text-xs font-medium text-neutral-300 hover:text-neutral-100 cursor-pointer select-none transition-colors">
                {locale.t('settings.about.whats_new').replace('{version}', appVersion)}
              </summary>
              <div class="px-3 pb-3 pt-1 text-xs text-neutral-400 space-y-2 max-h-64 overflow-y-auto">
                {#if releaseNotesLoading}
                  <div class="flex items-center gap-2 py-2">
                    <div class="w-3.5 h-3.5 border-2 border-indigo-400 border-t-transparent rounded-full animate-spin"></div>
                    <span>{locale.t('settings.about.fetching_notes')}</span>
                  </div>
                {:else if releaseNotesError}
                  <p class="text-red-400">{locale.t('settings.about.release_notes_error').replace('{error}', releaseNotesError ?? '')}</p>
                {:else if releaseNotes.length > 0}
                  {#each releaseNotes as release, i}
                    <p class="text-neutral-300 font-medium {i > 0 ? 'mt-3 pt-3 border-t border-neutral-800' : ''}">{release.version}</p>
                    <div class="release-body">
                      {@html renderReleaseBody(release.body)}
                    </div>
                  {/each}
                {:else}
                  <p class="text-neutral-500">{locale.t('settings.about.no_notes')}</p>
                {/if}
              </div>
            </details>

            <div class="space-y-2">
              {#if updateState === "idle"}
                <button
                  onclick={checkForUpdates}
                  class="px-4 py-2 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-sm transition-colors cursor-pointer"
                >
                  {locale.t('settings.about.check_updates')}
                </button>

              {:else if updateState === "checking"}
                <div class="flex items-center gap-2 text-sm text-neutral-400">
                  <div class="w-4 h-4 border-2 border-indigo-400 border-t-transparent rounded-full animate-spin"></div>
                  {locale.t('settings.about.checking_updates')}
                </div>

              {:else if updateState === "up-to-date"}
                <div class="flex items-center gap-2 text-sm text-emerald-400">
                  <svg class="w-4 h-4" fill="none" viewBox="0 0 24 24" stroke="currentColor"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 13l4 4L19 7" /></svg>
                  {locale.t('settings.about.up_to_date')}
                </div>
                <button
                  onclick={checkForUpdates}
                  class="text-xs text-neutral-500 hover:text-neutral-300 transition-colors cursor-pointer"
                >
                  {locale.t('settings.about.check_again')}
                </button>

              {:else if updateState === "available"}
                <div class="px-3 py-2 bg-indigo-900/30 border border-indigo-800/50 rounded-lg">
                  <p class="text-sm text-indigo-200 mb-2">{locale.t('settings.about.version_available').replace('{version}', updateVersion)}</p>
                  {#if isBrowserMode && !updateObj}
                    {#if browserUpdateMode === "local"}
                      <p class="text-xs text-indigo-200/80 mb-2">{locale.t('settings.about.switch_to_app_mode_hint')}</p>
                      <button
                        onclick={downloadAndInstallUpdate}
                        class="px-4 py-1.5 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-sm transition-colors cursor-pointer"
                      >
                        {locale.t('settings.about.switch_to_app_mode')}
                      </button>
                    {:else}
                      <p class="text-xs text-indigo-200/80">{locale.t('settings.about.redeploy_to_update')}</p>
                    {/if}
                  {:else if managedUpdateCommand}
                    <p class="text-xs text-indigo-200/80 mb-1">{locale.t('updater.package_manager_hint')}</p>
                    <code class="block select-all rounded bg-black/30 px-2 py-1 font-mono text-xs text-indigo-100">{managedUpdateCommand}</code>
                  {:else}
                    <button
                      onclick={downloadAndInstallUpdate}
                      class="px-4 py-1.5 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-sm transition-colors cursor-pointer"
                    >
                      {locale.t('settings.about.download_install')}
                    </button>
                  {/if}
                </div>

              {:else if updateState === "downloading"}
                <div class="px-3 py-2 bg-indigo-900/30 border border-indigo-800/50 rounded-lg space-y-2">
                  <div class="flex items-center justify-between text-xs text-neutral-400">
                    <span>{locale.t('settings.about.downloading_version').replace('{version}', updateVersion)}</span>
                    {#if updateTotal > 0}
                      <span class="tabular-nums">{updatePercent}%</span>
                    {/if}
                  </div>
                  <div class="w-full bg-neutral-700 rounded-full h-1.5 overflow-hidden">
                    <div
                      class="bg-indigo-500 h-full rounded-full transition-[width] duration-300"
                      style="width: {updateTotal > 0 ? updatePercent : 33}%"
                      class:animate-pulse={updateTotal === 0}
                    ></div>
                  </div>
                </div>

              {:else if updateState === "ready"}
                <div class="px-3 py-2 bg-emerald-900/30 border border-emerald-800/50 rounded-lg">
                  <p class="text-sm text-emerald-200 mb-2">{locale.t('settings.about.update_ready').replace('{version}', updateVersion)}</p>
                  <button
                    onclick={async () => { try { await stopComfyui(); } catch (e) { console.warn("Failed to stop ComfyUI before relaunch:", e); } if (isTauri) { const { relaunch } = await import("@tauri-apps/plugin-process"); await relaunch(); } else { window.location.reload(); } }}
                    class="px-4 py-1.5 bg-emerald-600 hover:bg-emerald-500 text-white rounded-lg text-sm transition-colors cursor-pointer"
                  >
                    {locale.t('updater.restart_now')}
                  </button>
                </div>

              {:else if updateState === "ready_to_install"}
                <div class="px-3 py-2 bg-emerald-900/30 border border-emerald-800/50 rounded-lg">
                  <p class="text-sm text-emerald-200 mb-2">{locale.t('updater.ready_to_install', { version: updateVersion })}</p>
                  <button
                    onclick={installReadyUpdate}
                    class="px-4 py-1.5 bg-emerald-600 hover:bg-emerald-500 text-white rounded-lg text-sm transition-colors cursor-pointer"
                  >
                    {locale.t('updater.install_and_restart')}
                  </button>
                </div>

              {:else if updateState === "error"}
                <div class="px-3 py-2 bg-red-900/30 border border-red-800/50 rounded-lg">
                  <p class="text-xs text-red-200">{updateError}</p>
                </div>
                <div class="flex items-center gap-3">
                  <button
                    onclick={checkForUpdates}
                    class="text-xs text-neutral-500 hover:text-neutral-300 transition-colors cursor-pointer"
                  >
                    {locale.t('settings.about.try_again')}
                  </button>
                  <button
                    onclick={() => openExternalUrl(RELEASES_PAGE_URL)}
                    class="text-xs text-neutral-500 hover:text-neutral-300 transition-colors cursor-pointer"
                  >
                    {locale.t('settings.about.open_releases_page')}
                  </button>
                </div>
              {/if}
            </div>

            {#if isTauri && packageManagerResolved && !managedUpdateCommand}
              <div>
                <label class="text-xs text-neutral-400 flex items-center gap-1 mb-1" for="auto-update-mode">
                  {locale.t('settings.about.auto_update')}
                  <InfoTip text={locale.t('settings.about.auto_update_desc')} />
                </label>
                <select
                  id="auto-update-mode"
                  value={updaterPrefs.autoUpdateMode}
                  onchange={(e) => updaterPrefs.setAutoUpdateMode((e.currentTarget as HTMLSelectElement).value as AutoUpdateMode)}
                  class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
                >
                  <option value="off">{locale.t('settings.about.auto_update_off')}</option>
                  <option value="download">{locale.t('settings.about.auto_update_download')}</option>
                  <option value="auto">{locale.t('settings.about.auto_update_auto')}</option>
                </select>
              </div>
            {/if}

            <!-- Troubleshooting -->
            <div class="space-y-2">
              <p class="text-xs text-neutral-400">{locale.t('settings.about.troubleshooting')}</p>
              <div class="flex items-center gap-3">
                <button
                  onclick={handleExportLogs}
                  disabled={exportingLogs}
                  class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-100 rounded-lg text-sm transition-colors cursor-pointer disabled:opacity-50"
                >
                  {#if exportingLogs}
                    {locale.t('settings.about.saving_logs')}
                  {:else}
                    {locale.t('settings.about.export_logs')}
                  {/if}
                </button>
                {#if logExportDone}
                  <span class="text-xs text-emerald-400">{locale.t('settings.about.saved')}</span>
                {/if}
              </div>
              {#if logExportError}
                <p class="text-xs text-red-400">{logExportError}</p>
              {/if}
              <p class="text-[11px] text-neutral-500">{locale.t('settings.about.export_logs_desc')}</p>
            </div>

            <!-- Backup & Restore -->
            <div class="flex items-center justify-between gap-3 rounded-lg border border-neutral-800 bg-neutral-950/60 px-3 py-2.5">
              <div class="flex items-center gap-1.5">
                <span class="text-xs font-medium text-neutral-200">{locale.t('settings.backup.title')}</span>
                <InfoTip text={locale.t('settings.backup.overview_tip')} />
              </div>
              <button
                type="button"
                onclick={() => (showBackupRestoreModal = true)}
                class="px-3.5 py-1.5 bg-neutral-800 hover:bg-neutral-700 text-neutral-100 rounded-lg text-xs font-medium transition-colors cursor-pointer"
              >
                {locale.t('settings.backup.open_button')}
              </button>
            </div>

            <div class="rounded-lg border border-neutral-800 bg-neutral-950 px-3 py-2">
              <p class="text-[11px] text-neutral-500">{locale.t('settings.about.data_dir_hint')}</p>
            </div>

            <!-- Support (hidden with the theme's hide-branding toggle) -->
            <div class="mooshie-branding rounded-lg border border-indigo-500/20 bg-indigo-500/5 px-3 py-3 space-y-2">
              <div class="flex items-center gap-2 text-indigo-400">
                <svg class="w-3.5 h-3.5 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/></svg>
                <p class="text-xs font-medium text-neutral-200">{locale.t('settings.about.support_title')}</p>
              </div>
              <p class="text-[11px] text-neutral-500">{locale.t('settings.about.support_desc')}</p>
              <div class="flex flex-wrap gap-2">
                <button
                  onclick={() => openExternalUrl('https://ko-fi.com/mooshieui')}
                  class="inline-flex items-center gap-1.5 px-3 py-1.5 text-xs rounded-lg border border-indigo-500/30 bg-indigo-500/10 hover:bg-indigo-500/20 text-indigo-300 transition-colors cursor-pointer"
                >
                  <svg class="w-3.5 h-3.5 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17 8h1a4 4 0 1 1 0 8h-1"/><path d="M3 8h14v9a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4Z"/><line x1="6" y1="2" x2="6" y2="4"/><line x1="10" y1="2" x2="10" y2="4"/><line x1="14" y1="2" x2="14" y2="4"/></svg>
                  {locale.t('settings.about.kofi_button')}
                </button>
                <button
                  onclick={() => openExternalUrl('https://github.com/sponsors/Mooshieblob1')}
                  class="inline-flex items-center gap-1.5 px-3 py-1.5 text-xs rounded-lg border border-indigo-500/30 bg-indigo-500/10 hover:bg-indigo-500/20 text-indigo-300 transition-colors cursor-pointer"
                >
                  <svg class="w-3.5 h-3.5 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/></svg>
                  {locale.t('settings.about.sponsors_button')}
                </button>
              </div>
            </div>
          </div>
        </section>
        {/if}

        {#if activeCategory === "developer" && generation.devModeUnlocked}
        <section class="bg-neutral-900 rounded-xl border border-amber-800/50 overflow-hidden mb-4">
          <div class="w-full flex items-center justify-between px-4 py-3 border-b border-amber-800/30">
            <span class="text-[10px] font-semibold tracking-widest text-amber-400 uppercase">{locale.t('settings.developer.title')}</span>
          </div>
          <div class="p-4 space-y-3">
            <label class="flex items-center gap-3 cursor-pointer select-none">
              <input
                type="checkbox"
                class="w-4 h-4 rounded accent-amber-400"
                bind:checked={generation.devMode}
              />
              <div>
                <p class="text-xs font-medium text-neutral-200">{locale.t('settings.developer.force_checkpoints')}</p>
                <p class="text-[11px] text-neutral-500 mt-0.5">{locale.t('settings.developer.force_checkpoints_desc')}</p>
              </div>
            </label>
            <label class="flex items-center gap-3 cursor-pointer select-none">
              <input
                type="checkbox"
                class="w-4 h-4 rounded accent-amber-400"
                bind:checked={generation.showTerminalLog}
              />
              <div>
                <p class="text-xs font-medium text-neutral-200">{locale.t('settings.developer.terminal_log')}</p>
                <p class="text-[11px] text-neutral-500 mt-0.5">{locale.t('settings.developer.terminal_log_desc')}</p>
              </div>
            </label>
          </div>
        </section>
        {/if}

        <p class="text-[10px] text-neutral-500"><span class="text-amber-400">*</span> {locale.t('settings.restart_required')}</p>

        {#if error}
          <div class="px-3 py-2 bg-red-900/30 border border-red-800/50 rounded-lg text-red-200 text-xs">
            {error}
          </div>
        {/if}
      {/if}
      </div>
      </div>
    </div>
  </div>
</div>

{#if showThemeCreatorModal}
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm p-4"
  onclick={(e) => { if (e.target === e.currentTarget) showThemeCreatorModal = false; }}
  onkeydown={(e) => { if (e.key === "Escape") showThemeCreatorModal = false; }}
  role="dialog"
  aria-modal="true"
  aria-labelledby="theme-creator-title"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-3xl max-h-[90vh] overflow-auto p-5 space-y-4">
    <div class="flex items-start justify-between gap-3">
      <div>
        <h3 id="theme-creator-title" class="text-sm font-semibold text-neutral-100">
          {draftEditingProfileId
            ? locale.t("settings.appearance.theme_modal_edit_title")
            : locale.t("settings.appearance.theme_modal_title")}
        </h3>
        <p class="text-xs text-neutral-400 mt-1">{locale.t("settings.appearance.theme_modal_desc")}</p>
      </div>
      <button
        type="button"
        class="px-2 py-1 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs cursor-pointer"
        onclick={() => { showThemeCreatorModal = false; }}
      >{locale.t("common.close")}</button>
    </div>

    <div>
      <label class="block text-xs text-neutral-400 mb-1">{locale.t("settings.appearance.custom_theme_name")}</label>
      <input
        type="text"
        bind:value={draftThemeName}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100"
        placeholder={locale.t("settings.appearance.custom_theme_name_placeholder")}
      />
    </div>

    <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-3 space-y-2">
      <p class="text-xs text-neutral-300 font-medium">{locale.t("settings.appearance.theme_colors")}</p>
      <div class="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] gap-2 text-[11px] text-neutral-500">
        <div>{locale.t("settings.appearance.dark_preview")}</div>
        <div>{locale.t("settings.appearance.light_preview")}</div>
        <div>{locale.t("settings.appearance.link_tones")}</div>
      </div>
      {#each THEME_TONE_FIELDS as field}
        <div class="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] gap-2 items-start">
          <div class="rounded border border-neutral-800 bg-neutral-900 p-2 space-y-1">
            <label class="block text-[11px] text-neutral-400">{locale.t(field.labelKey)}</label>
            <div class="flex gap-2">
              <input
                type="color"
                value={draftThemeDark[field.key]}
                oninput={(event) => updateDraftTone("dark", field.key, (event.target as HTMLInputElement).value)}
                class="h-9 w-12 rounded border border-neutral-700 bg-neutral-800"
              />
              <input
                type="text"
                value={draftThemeDark[field.key]}
                onblur={(event) => updateDraftTone("dark", field.key, (event.target as HTMLInputElement).value)}
                class="flex-1 bg-neutral-800 border border-neutral-700 rounded px-2 py-1 text-xs text-neutral-100"
                placeholder="#000000"
              />
            </div>
          </div>
          <div class="rounded border border-neutral-800 bg-neutral-900 p-2 space-y-1">
            <label class="block text-[11px] text-neutral-400">{locale.t(field.labelKey)}</label>
            <div class="flex gap-2">
              <input
                type="color"
                value={draftThemeLight[field.key]}
                oninput={(event) => updateDraftTone("light", field.key, (event.target as HTMLInputElement).value)}
                class="h-9 w-12 rounded border border-neutral-700 bg-neutral-800"
              />
              <input
                type="text"
                value={draftThemeLight[field.key]}
                onblur={(event) => updateDraftTone("light", field.key, (event.target as HTMLInputElement).value)}
                class="flex-1 bg-neutral-800 border border-neutral-700 rounded px-2 py-1 text-xs text-neutral-100"
                placeholder="#ffffff"
              />
            </div>
          </div>
          <label class="inline-flex items-center gap-1 text-[11px] text-neutral-400 pt-7">
            <input type="checkbox" bind:checked={draftToneLinked[field.key]} class="accent-indigo-500" />
            <span>{locale.t("settings.appearance.link")}</span>
          </label>
        </div>
      {/each}
    </div>

    <div class="grid grid-cols-1 md:grid-cols-2 gap-3">
      <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-3 space-y-2">
        <label class="block text-xs text-neutral-400">{locale.t("settings.appearance.background_image")}</label>
        <input type="file" accept="image/*" onchange={(event) => setDraftThemeImage("background", event)} class="block w-full text-xs text-neutral-300" />
        <label class="flex items-center justify-between text-xs text-neutral-400">
          {locale.t("settings.appearance.background_fade")}
          <span>{Math.round(draftThemeBackgroundFade * 100)}%</span>
        </label>
        <input type="range" min="0.35" max="0.95" step="0.05" bind:value={draftThemeBackgroundFade} class="w-full accent-indigo-500" />
      </div>
      <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-3 space-y-2">
        <label class="block text-xs text-neutral-400">{locale.t("settings.appearance.logo_image")}</label>
        <input type="file" accept="image/*" onchange={(event) => setDraftThemeImage("logo", event)} class="block w-full text-xs text-neutral-300" />
        <div class="h-14 w-14 rounded-lg border border-neutral-700 bg-neutral-900 flex items-center justify-center overflow-hidden">
          {#if draftThemeLogoImage}
            <img src={draftThemeLogoImage} alt={locale.t("settings.appearance.draft_logo_alt")} class="h-full w-full object-contain" />
          {:else}
            <span class="text-[10px] text-neutral-500">{locale.t("settings.appearance.status_off")}</span>
          {/if}
        </div>
        <p class="text-[10px] text-neutral-500">{locale.t("settings.appearance.logo_crop_hint")}</p>
      </div>
    </div>

    <label class="inline-flex items-center gap-2 text-xs text-neutral-300">
      <input type="checkbox" bind:checked={draftThemeHideBranding} class="accent-indigo-500" />
      {locale.t("settings.appearance.hide_branding")}
    </label>

    <div class="flex justify-end gap-2 pt-1">
      <button
        type="button"
        class="px-4 py-2 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs cursor-pointer"
        onclick={() => { showThemeCreatorModal = false; }}
      >{locale.t("common.cancel")}</button>
      <button
        type="button"
        class="px-4 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-medium cursor-pointer"
        onclick={createThemeProfileFromDraft}
      >{draftEditingProfileId ? locale.t("common.save") : locale.t("settings.appearance.create_theme")}</button>
    </div>
  </div>
</div>
{/if}

{#if showLogoCropModal && pendingLogoDataUrl}
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm p-4"
  onclick={(e) => { if (e.target === e.currentTarget) showLogoCropModal = false; }}
  onkeydown={(e) => { if (e.key === "Escape") showLogoCropModal = false; }}
  role="dialog"
  aria-modal="true"
  aria-labelledby="logo-crop-title"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-md p-5 space-y-3">
    <h3 id="logo-crop-title" class="text-sm font-semibold text-neutral-100">{locale.t("settings.appearance.logo_crop_title")}</h3>
    <p class="text-xs text-neutral-400">{locale.t("settings.appearance.logo_crop_desc")}</p>

    <div class="w-56 h-56 mx-auto rounded-xl border border-neutral-700 overflow-hidden bg-neutral-950 relative">
      <img
        src={pendingLogoDataUrl}
        alt={locale.t("settings.appearance.crop_source_alt")}
        class="absolute inset-0 w-full h-full object-cover"
        style="transform: translate({logoCropPanX * 20}%, {logoCropPanY * 20}%) scale({logoCropZoom}); transform-origin: center;"
      />
    </div>

    <div class="space-y-2">
      <label class="block text-xs text-neutral-400">
        {locale.t("settings.appearance.crop_zoom")}
        <input type="range" min="1" max="3" step="0.05" bind:value={logoCropZoom} class="w-full mt-1 accent-indigo-500" />
      </label>
      <label class="block text-xs text-neutral-400">
        {locale.t("settings.appearance.crop_horizontal")}
        <input type="range" min="-1" max="1" step="0.01" bind:value={logoCropPanX} class="w-full mt-1 accent-indigo-500" />
      </label>
      <label class="block text-xs text-neutral-400">
        {locale.t("settings.appearance.crop_vertical")}
        <input type="range" min="-1" max="1" step="0.01" bind:value={logoCropPanY} class="w-full mt-1 accent-indigo-500" />
      </label>
    </div>

    <div class="flex justify-end gap-2">
      <button
        type="button"
        class="px-4 py-2 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs cursor-pointer"
        onclick={() => { showLogoCropModal = false; pendingLogoDataUrl = null; }}
      >{locale.t("common.cancel")}</button>
      <button
        type="button"
        class="px-4 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-xs font-medium cursor-pointer"
        onclick={confirmLogoCrop}
      >{locale.t("settings.appearance.apply_crop")}</button>
    </div>
  </div>
</div>
{/if}

<!-- About MooshieUI Modal -->
{#if showAboutModal}
<div
  use:portal
  class="fixed inset-0 bg-black/70 z-50 flex items-center justify-center p-4"
  onclick={(e) => { if (e.target === e.currentTarget) showAboutModal = false; }}
  onkeydown={(e) => { if (e.key === 'Escape') showAboutModal = false; }}
  role="dialog"
  aria-modal="true"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-sm p-6 space-y-5">
    <!-- Header -->
    <div class="flex items-start justify-between">
      <div>
        <h3 class="text-base font-semibold text-neutral-100">{locale.t('settings.about.modal_title')}</h3>
        <p class="text-xs text-neutral-500 mt-0.5">{locale.t('settings.about.version')} {appVersion}</p>
      </div>
      <button
        onclick={() => (showAboutModal = false)}
        class="w-7 h-7 flex items-center justify-center rounded-lg hover:bg-neutral-700 text-neutral-400 hover:text-neutral-200 transition-colors cursor-pointer"
        aria-label={locale.t('common.close')}
      >
        <svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
      </button>
    </div>

    <p class="text-xs text-neutral-400">{locale.t('settings.about.modal_tagline')}</p>

    <!-- Links -->
    <div class="space-y-2">
      <button
        onclick={() => openExternalUrl('https://github.com/Mooshieblob1/MooshieUI')}
        class="w-full flex items-center gap-3 px-4 py-2.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-200 text-sm transition-colors cursor-pointer text-left"
      >
        <svg class="w-4 h-4 shrink-0 text-neutral-400" viewBox="0 0 24 24" fill="currentColor"><path d="M12 0C5.37 0 0 5.37 0 12c0 5.3 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 21.795 24 17.295 24 12c0-6.63-5.37-12-12-12"/></svg>
        {locale.t('settings.about.github_button')}
      </button>

      <button
        onclick={() => openExternalUrl('https://gpu.garden')}
        class="w-full flex items-center gap-3 px-4 py-2.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-200 text-sm transition-colors cursor-pointer text-left"
      >
        <svg class="w-4 h-4 shrink-0 text-neutral-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>
        {locale.t('settings.about.gpu_garden_button')}
      </button>

      <button
        onclick={() => openExternalUrl('https://ko-fi.com/mooshieui')}
        class="w-full flex items-center gap-3 px-4 py-2.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-200 text-sm transition-colors cursor-pointer text-left"
      >
        <svg class="w-4 h-4 shrink-0 text-neutral-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17 8h1a4 4 0 1 1 0 8h-1"/><path d="M3 8h14v9a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4Z"/><line x1="6" y1="2" x2="6" y2="4"/><line x1="10" y1="2" x2="10" y2="4"/><line x1="14" y1="2" x2="14" y2="4"/></svg>
        {locale.t('settings.about.kofi_button')}
      </button>

      <button
        onclick={() => openExternalUrl('https://github.com/sponsors/Mooshieblob1')}
        class="w-full flex items-center gap-3 px-4 py-2.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-200 text-sm transition-colors cursor-pointer text-left"
      >
        <svg class="w-4 h-4 shrink-0 text-neutral-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/></svg>
        {locale.t('settings.about.sponsors_button')}
      </button>

      <button
        onclick={() => { showAboutModal = false; showReportModal = true; }}
        class="w-full flex items-center gap-3 px-4 py-2.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-200 text-sm transition-colors cursor-pointer text-left"
      >
        <svg class="w-4 h-4 shrink-0 text-neutral-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 4h16c1.1 0 2 .9 2 2v12c0 1.1-.9 2-2 2H4c-1.1 0-2-.9-2-2V6c0-1.1.9-2 2-2z"/><polyline points="22,6 12,13 2,6"/></svg>
        {locale.t('settings.about.report_issue_button')}
      </button>
    </div>
  </div>
</div>
{/if}

<!-- Report an Issue Modal -->
{#if showReportModal}
<div
  use:portal
  class="fixed inset-0 bg-black/70 z-50 flex items-center justify-center p-4"
  onclick={(e) => { if (e.target === e.currentTarget) showReportModal = false; }}
  onkeydown={(e) => { if (e.key === 'Escape') showReportModal = false; }}
  role="dialog"
  aria-modal="true"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-md p-6 space-y-4">
    <!-- Header -->
    <div class="flex items-center justify-between">
      <h3 class="text-base font-semibold text-neutral-100">{locale.t('settings.about.report_title')}</h3>
      <button
        onclick={() => showReportModal = false}
        class="w-7 h-7 flex items-center justify-center rounded-lg hover:bg-neutral-700 text-neutral-400 hover:text-neutral-200 transition-colors cursor-pointer"
        aria-label={locale.t('common.close')}
      >
        <svg class="w-4 h-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
      </button>
    </div>

    <div class="space-y-3">
      <!-- Name -->
      <div>
        <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.about.report_name_label')}</label>
        <input
          type="text"
          bind:value={reportName}
          placeholder={locale.t('settings.about.report_name_placeholder')}
          class="w-full px-3 py-2 bg-neutral-800 border border-neutral-700 rounded-lg text-sm text-neutral-100 placeholder-neutral-600 focus:outline-none focus:border-indigo-500 transition-colors"
        />
      </div>

      <!-- Email -->
      <div>
        <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.about.report_email_label')}</label>
        <input
          type="email"
          bind:value={reportEmail}
          placeholder={locale.t('settings.about.report_email_placeholder')}
          class="w-full px-3 py-2 bg-neutral-800 border border-neutral-700 rounded-lg text-sm text-neutral-100 placeholder-neutral-600 focus:outline-none focus:border-indigo-500 transition-colors"
        />
      </div>

      <!-- Message -->
      <div>
        <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.about.report_message_label')}</label>
        <textarea
          bind:value={reportMessage}
          placeholder={locale.t('settings.about.report_message_placeholder')}
          rows="5"
          class="w-full px-3 py-2 bg-neutral-800 border border-neutral-700 rounded-lg text-sm text-neutral-100 placeholder-neutral-600 focus:outline-none focus:border-indigo-500 transition-colors resize-y"
        ></textarea>
      </div>
    </div>

    <div class="flex gap-3 justify-end pt-1">
      <button
        onclick={() => showReportModal = false}
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-300 rounded-lg text-sm transition-colors cursor-pointer"
      >
        {locale.t('common.cancel')}
      </button>
      <button
        onclick={openReportInMail}
        disabled={!reportMessage.trim()}
        class="px-4 py-2 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-sm transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
      >
        {locale.t('settings.about.report_send')}
      </button>
    </div>
  </div>
</div>
{/if}

{#if showModelManager}
  <ModelManagerModal mobileFriendly={mobileFriendly} onclose={() => (showModelManager = false)} />
{/if}

<BackupRestoreModal
  open={showBackupRestoreModal}
  isAdmin={isAdmin}
  onclose={() => (showBackupRestoreModal = false)}
  onConfigRestored={loadConfig}
/>

{#if mobileFriendly && showScrollToTop}
  <button
    type="button"
    onclick={scrollSettingsToTop}
    class="fixed left-4 z-40 flex h-11 w-11 items-center justify-center rounded-full border border-neutral-700 bg-neutral-900/95 text-neutral-200 shadow-lg backdrop-blur transition-colors hover:border-indigo-500 hover:bg-neutral-800 hover:text-white active:scale-95"
    style="bottom: calc(env(safe-area-inset-bottom) + 4.5rem);"
    title={locale.t("common.go_to_top")}
    aria-label={locale.t("common.go_to_top")}
  >
    <svg xmlns="http://www.w3.org/2000/svg" class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m18 15-6-6-6 6"/></svg>
  </button>
{/if}

{#if showQualityTagsWarning}
<div use:portal class="fixed inset-0 bg-black/70 z-50 flex items-center justify-center" role="dialog">
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl p-6 max-w-md mx-4 shadow-2xl">
    <h3 class="text-sm font-semibold text-neutral-100 mb-3">{locale.t('settings.quality_warning.title')}</h3>
    <p class="text-xs text-neutral-400 mb-2">{locale.t('settings.quality_warning.body', { tags: 'masterpiece, best quality, score_9' })}</p>
    <p class="text-xs text-neutral-400 mb-4">{locale.t('settings.quality_warning.body2')}</p>
    <div class="flex gap-3 justify-end">
      <button
        onclick={() => { showQualityTagsWarning = false; }}
        class="px-4 py-2 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-xs font-medium transition-colors cursor-pointer"
      >
        {locale.t('settings.quality_warning.keep')}
      </button>
      <button
        onclick={() => {
          generation.autoQualityTags = false;
          generation.saveSettings();
          showQualityTagsWarning = false;
        }}
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-400 rounded-lg text-xs transition-colors cursor-pointer"
      >
        {locale.t('settings.quality_warning.disable')}
      </button>
    </div>
  </div>
</div>
{/if}

{#if showAdvancedModeWarning}
<div use:portal class="fixed inset-0 bg-black/70 z-50 flex items-center justify-center" role="dialog">
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl p-6 max-w-md mx-4 shadow-2xl">
    <h3 class="text-sm font-semibold text-neutral-100 mb-3">{locale.t('settings.advanced_mode.warning_title')}</h3>
    <p class="text-xs text-neutral-400 mb-4">{locale.t('settings.advanced_mode.warning_body')}</p>
    <div class="flex gap-3 justify-end">
      <button
        onclick={() => { showAdvancedModeWarning = false; }}
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-400 rounded-lg text-xs transition-colors cursor-pointer"
      >
        {locale.t('settings.advanced_mode.cancel')}
      </button>
      <button
        onclick={() => {
          generation.advancedMode = true;
          generation.saveSettings();
          showAdvancedModeWarning = false;
        }}
        class="px-4 py-2 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg text-xs font-medium transition-colors cursor-pointer"
      >
        {locale.t('settings.advanced_mode.enable')}
      </button>
    </div>
  </div>
</div>
{/if}

<!-- Add Account Modal -->
{#if showAddAccountModal}
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm"
  onclick={(e) => { if (e.target === e.currentTarget) showAddAccountModal = false; }}
  onkeydown={(e) => { if (e.key === 'Escape') showAddAccountModal = false; }}
  role="dialog"
  aria-modal="true"
  aria-labelledby="add-account-title"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-sm p-6 space-y-4">
    <h3 id="add-account-title" class="text-sm font-medium text-neutral-100">{locale.t('settings.lan.add_lan_account')}</h3>
    <div class="space-y-3">
      <div>
        <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.lan.username')}</label>
        <input
          type="text"
          bind:value={lanNewUser}
          placeholder={locale.t('settings.lan.enter_username')}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
        />
      </div>
      <div>
        <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.lan.password')}</label>
        <input
          type="password"
          bind:value={lanNewPass}
          placeholder={locale.t('settings.lan.password_min_placeholder')}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
        />
      </div>
      {#if lanAuthError}
        <p class="text-xs text-red-400">{lanAuthError}</p>
      {/if}
    </div>
    <div class="flex justify-end gap-2 pt-2">
      <button
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-400 rounded-lg text-xs transition-colors cursor-pointer"
        onclick={() => { showAddAccountModal = false; }}
      >{locale.t('common.cancel')}</button>
      <button
        class="px-4 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer {lanAuthBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
        disabled={lanAuthBusy}
        onclick={async () => { await createLanAccount(); if (!lanAuthError) showAddAccountModal = false; }}
      >{locale.t('settings.lan.create_account')}</button>
    </div>
  </div>
</div>
{/if}

<!-- Reset Password Modal (admin) -->
{#if showResetPasswordModal}
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm"
  onclick={(e) => { if (e.target === e.currentTarget) showResetPasswordModal = false; }}
  onkeydown={(e) => { if (e.key === 'Escape') showResetPasswordModal = false; }}
  role="dialog"
  aria-modal="true"
  aria-labelledby="reset-password-title"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-sm p-6 space-y-4">
    <h3 id="reset-password-title" class="text-sm font-medium text-neutral-100">{locale.t('settings.lan.reset_password')}</h3>
    <p class="text-xs text-neutral-400">{locale.t('settings.lan.reset_password_body', { user: resetTargetUser })}</p>
    <div>
      <label class="block text-xs text-neutral-400 mb-1">{locale.t('settings.lan.temp_password')}</label>
      <input
        type="password"
        bind:value={resetTempPass}
        placeholder={locale.t('settings.lan.password_min_placeholder')}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500 transition-colors"
        onkeydown={(e) => { if (e.key === 'Enter') adminResetPassword(); }}
      />
    </div>
    {#if resetError}
      <p class="text-xs text-red-400">{resetError}</p>
    {/if}
    {#if resetSuccess}
      <p class="text-xs text-green-400">{locale.t('settings.lan.reset_success')}</p>
    {/if}
    <div class="flex justify-end gap-2 pt-2">
      <button
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-400 rounded-lg text-xs transition-colors cursor-pointer"
        onclick={() => { showResetPasswordModal = false; }}
      >{locale.t('common.close')}</button>
      {#if !resetSuccess}
      <button
        class="px-4 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer {resetBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-amber-600 hover:bg-amber-500 text-white'}"
        disabled={resetBusy}
        onclick={adminResetPassword}
      >{locale.t('settings.lan.reset_password_btn')}</button>
      {/if}
    </div>
  </div>
</div>
{/if}

<!-- Delete Account Confirmation Modal -->
{#if showDeleteModal}
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm"
  onclick={(e) => { if (e.target === e.currentTarget) showDeleteModal = false; }}
  onkeydown={(e) => { if (e.key === 'Escape') showDeleteModal = false; }}
  role="dialog"
  aria-modal="true"
  aria-labelledby="delete-account-title"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-sm p-6 space-y-4">
    <h3 id="delete-account-title" class="text-sm font-medium text-neutral-100">{locale.t('settings.lan.delete_account')}</h3>
    <p class="text-xs text-neutral-400">{locale.t('settings.lan.delete_confirm', { user: deleteTargetUser })}</p>

    <label class="flex items-start gap-2 cursor-pointer">
      <input
        type="checkbox"
        bind:checked={deleteKeepData}
        class="mt-0.5 accent-indigo-600"
      />
      <div>
        <span class="text-xs text-neutral-300">{locale.t('settings.lan.keep_user_data')}</span>
        <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t('settings.lan.keep_user_data_desc')}</p>
      </div>
    </label>

    {#if !deleteKeepData}
      <p class="text-[10px] text-red-400 bg-red-400/10 rounded-lg px-3 py-2">
        {locale.t('settings.lan.delete_images_warning', { user: deleteTargetUser })}
      </p>
    {/if}

    <div class="flex justify-end gap-2 pt-2">
      <button
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-400 rounded-lg text-xs transition-colors cursor-pointer"
        onclick={() => { showDeleteModal = false; }}
      >{locale.t('common.cancel')}</button>
      <button
        class="px-4 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer {lanAuthBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-red-600 hover:bg-red-500 text-white'}"
        disabled={lanAuthBusy}
        onclick={async () => { await deleteLanAccount(deleteTargetUser, deleteKeepData); showDeleteModal = false; }}
      >{locale.t('settings.lan.delete_account_btn')}</button>
    </div>
  </div>
</div>
{/if}

{#if showStorageModal}
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60"
  onclick={(e) => { if (e.target === e.currentTarget) showStorageModal = false; }}
  onkeydown={(e) => { if (e.key === 'Escape') showStorageModal = false; }}
  role="dialog"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl p-5 w-80 space-y-3">
    <h3 class="text-sm font-medium text-neutral-200">{locale.t('settings.lan.storage_limit_title', { user: storageTargetUser })}</h3>
    <p class="text-xs text-neutral-400">{locale.t('settings.lan.storage_limit_desc')}</p>
    <input
      type="text"
      inputmode="decimal"
      min="0.1"
      max="100"
      step="0.1"
      bind:value={storageInputGB}
      class="w-full px-3 py-2 rounded-lg bg-neutral-800 border border-neutral-700 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500"
    />
    {#if storageError}
      <p class="text-xs text-red-400">{storageError}</p>
    {/if}
    <div class="flex justify-end gap-2 pt-1">
      <button
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-400 rounded-lg text-xs transition-colors cursor-pointer"
        onclick={() => { showStorageModal = false; }}
      >{locale.t('common.cancel')}</button>
      <button
        class="px-4 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer {storageBusy ? 'bg-neutral-700 text-neutral-500' : 'bg-indigo-600 hover:bg-indigo-500 text-white'}"
        disabled={storageBusy}
        onclick={applyStorageLimit}
      >{locale.t('common.save')}</button>
    </div>
  </div>
</div>
{/if}

<!-- Account Actions Modal -->
{#if showAccountActionsModal && actionsTargetAccount}
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm"
  onclick={(e) => { if (e.target === e.currentTarget) showAccountActionsModal = false; }}
  onkeydown={(e) => { if (e.key === 'Escape') showAccountActionsModal = false; }}
  role="dialog"
  aria-modal="true"
  tabindex="-1"
>
  <div class="bg-neutral-900 border border-neutral-700 rounded-xl shadow-2xl w-full max-w-xs p-5 space-y-3">
    <div class="flex items-center gap-2">
      <span class="inline-block w-2 h-2 rounded-full shrink-0 {actionsTargetAccount.online ? 'bg-green-500' : 'bg-neutral-600'}"></span>
      <h3 class="text-sm font-medium text-neutral-100 truncate">{actionsTargetAccount.username}</h3>
      {#if actionsTargetAccount.role === "moderator"}
        <span class="text-[10px] px-1.5 py-0.5 rounded bg-indigo-600/30 text-indigo-300 font-medium shrink-0">{locale.t('common.role_mod')}</span>
      {/if}
      {#if actionsTargetAccount.role === "admin"}
        <span class="text-[10px] px-1.5 py-0.5 rounded bg-amber-600/30 text-amber-300 font-medium shrink-0">{locale.t('common.role_admin')}</span>
      {/if}
    </div>
    <div class="flex flex-col gap-2">
      {#if isAdmin}
        <button
          class="w-full px-3 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer text-left {actionsTargetAccount.role === 'admin' ? 'bg-amber-600/20 text-amber-300 hover:bg-amber-600/30' : 'bg-neutral-800 text-neutral-300 hover:bg-neutral-700'}"
          disabled={lanAuthBusy}
          onclick={() => { toggleAdminRole(actionsTargetAccount!.username, actionsTargetAccount!.role); showAccountActionsModal = false; }}
        >{actionsTargetAccount.role === "admin" ? locale.t('settings.lan.revoke_admin') : locale.t('settings.lan.make_admin')}</button>
        <p class="text-[10px] text-neutral-500 leading-snug">{locale.t('settings.lan.admin_role_hint')}</p>
        {#if actionsTargetAccount.role !== "admin"}
          <button
            class="w-full px-3 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer text-left {actionsTargetAccount.role === 'moderator' ? 'bg-indigo-600/20 text-indigo-300 hover:bg-indigo-600/30' : 'bg-neutral-800 text-neutral-300 hover:bg-neutral-700'}"
            disabled={lanAuthBusy}
            onclick={() => { toggleAccountRole(actionsTargetAccount!.username, actionsTargetAccount!.role); showAccountActionsModal = false; }}
          >{actionsTargetAccount.role === "moderator" ? locale.t('settings.lan.revoke_moderator') : locale.t('settings.lan.make_moderator')}</button>
        {/if}
      {/if}
      <button
        class="w-full px-3 py-2 rounded-lg text-xs font-medium bg-neutral-800 text-cyan-400 hover:bg-neutral-700 transition-colors cursor-pointer text-left"
        disabled={lanAuthBusy}
        onclick={() => { storageTargetUser = actionsTargetAccount!.username; storageInputGB = locale.formatDecimalForInput(actionsTargetAccount!.storage_limit_bytes / (1024 * 1024 * 1024), 1); storageError = null; showAccountActionsModal = false; showStorageModal = true; }}
      >{locale.t('settings.lan.storage_limit_btn', { size: locale.formatBytes(actionsTargetAccount.storage_limit_bytes) })}</button>
      {#if actionsTargetAccount.role === 'user'}
      <button
        class="w-full px-3 py-2 rounded-lg text-xs font-medium transition-colors cursor-pointer text-left {actionsTargetAccount.can_use_modelhub ? 'bg-emerald-600/20 text-emerald-300 hover:bg-emerald-600/30' : 'bg-neutral-800 text-neutral-300 hover:bg-neutral-700'}"
        disabled={lanAuthBusy}
        onclick={() => { toggleModelhubAccess(actionsTargetAccount!.username, actionsTargetAccount!.can_use_modelhub); showAccountActionsModal = false; }}
      >{actionsTargetAccount.can_use_modelhub ? locale.t('settings.lan.revoke_modelhub') : locale.t('settings.lan.grant_modelhub')}</button>
      {/if}
      <button
        class="w-full px-3 py-2 rounded-lg text-xs font-medium bg-neutral-800 text-amber-400 hover:bg-neutral-700 transition-colors cursor-pointer text-left"
        disabled={lanAuthBusy}
        onclick={() => { resetTargetUser = actionsTargetAccount!.username; resetTempPass = ''; resetError = null; resetSuccess = false; showAccountActionsModal = false; showResetPasswordModal = true; }}
      >{locale.t('settings.lan.reset_password')}</button>
      <button
        class="w-full px-3 py-2 rounded-lg text-xs font-medium bg-neutral-800 text-red-400 hover:bg-neutral-700 transition-colors cursor-pointer text-left"
        disabled={lanAuthBusy}
        onclick={() => { deleteTargetUser = actionsTargetAccount!.username; deleteKeepData = true; showAccountActionsModal = false; showDeleteModal = true; }}
      >{locale.t('settings.lan.remove_account')}</button>
    </div>
    <div class="flex justify-end pt-1">
      <button
        class="px-4 py-2 bg-neutral-800 hover:bg-neutral-700 text-neutral-400 rounded-lg text-xs transition-colors cursor-pointer"
        onclick={() => { showAccountActionsModal = false; }}
      >{locale.t('common.close')}</button>
    </div>
  </div>
</div>
{/if}
