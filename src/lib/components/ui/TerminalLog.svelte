<script lang="ts">
  import { onMount, onDestroy, tick } from "svelte";
  import { getLogs } from "../../utils/api.js";
  import { getLogSnapshot } from "../../utils/log-buffer.js";
  import { exportDiagnosticLogsFile } from "../../utils/exportLogs.js";
  import { portal } from "../../utils/portal.js";
  import {
    computeClearAnchor,
    filterLogEntries,
    sliceAfterClear,
    type ClearAnchor,
    type LogLevel,
  } from "../../utils/terminalLog.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { terminalLog, type TerminalLogTab } from "../../stores/terminalLog.svelte.js";

  let {
    onclose,
    mobile = false,
  }: {
    onclose: () => void;
    mobile?: boolean;
  } = $props();

  let rawLinesByTab = $state<Record<TerminalLogTab, string[]>>({
    comfyui: [],
    app: [],
    console: [],
  });
  let clearAnchors = $state<Record<TerminalLogTab, ClearAnchor | null>>({
    comfyui: null,
    app: null,
    console: null,
  });
  let errorsOnly = $state(false);
  let searchQuery = $state("");
  let autoScroll = $state(true);
  let panelHeight = $state(260);
  let copied = $state(false);
  let exporting = $state(false);
  let logEl = $state<HTMLElement | null>(null);
  let intervalId: ReturnType<typeof setInterval> | null = null;

  // Drag-to-resize state — plain vars, no reactivity needed.
  let dragging = false;
  let dragStartY = 0;
  let dragStartHeight = 0;

  const activeTab = $derived(terminalLog.activeTab);
  const sliced = $derived(sliceAfterClear(rawLinesByTab[activeTab], clearAnchors[activeTab]));
  const visibleEntries = $derived(
    filterLogEntries(sliced.lines, sliced.offset, errorsOnly, searchQuery),
  );

  async function fetchLogs(tab: TerminalLogTab = activeTab) {
    try {
      const next =
        tab === "console" ? getLogSnapshot() : await getLogs(tab, 800);
      rawLinesByTab = { ...rawLinesByTab, [tab]: next };
    } catch {
      // silently ignore transient poll failures
    }
  }

  function startPolling() {
    stopPolling();
    void fetchLogs(activeTab);
    intervalId = setInterval(() => void fetchLogs(activeTab), 1500);
  }

  function stopPolling() {
    if (intervalId !== null) {
      clearInterval(intervalId);
      intervalId = null;
    }
  }

  $effect(() => {
    const tab = activeTab;
    void fetchLogs(tab);
  });

  $effect(() => {
    void visibleEntries.length;
    void activeTab;
    if (autoScroll && logEl) {
      tick().then(() => {
        if (logEl) logEl.scrollTop = logEl.scrollHeight;
      });
    }
  });

  $effect(() => {
    if (!mobile) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onclose();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  });

  function onScroll() {
    if (!logEl) return;
    const atBottom = logEl.scrollHeight - logEl.scrollTop - logEl.clientHeight < 8;
    autoScroll = atBottom;
  }

  function scrollToBottom() {
    autoScroll = true;
    tick().then(() => {
      if (logEl) logEl.scrollTop = logEl.scrollHeight;
    });
  }

  async function copyAll() {
    const text = visibleEntries.map((e) => e.text).join("\n");
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
      setTimeout(() => {
        copied = false;
      }, 1800);
    } catch (e) {
      console.warn("Clipboard write failed:", e);
    }
  }

  async function handleExport() {
    if (exporting) return;
    exporting = true;
    try {
      await exportDiagnosticLogsFile();
    } catch (e) {
      console.warn("Diagnostic log export failed:", e);
    } finally {
      exporting = false;
    }
  }

  function clearDisplay() {
    const current = rawLinesByTab[activeTab];
    clearAnchors = {
      ...clearAnchors,
      [activeTab]: computeClearAnchor(current),
    };
  }

  function selectTab(tab: TerminalLogTab) {
    terminalLog.activeTab = tab;
    autoScroll = true;
  }

  // Drag-resize handle
  function onDragStart(e: MouseEvent | TouchEvent) {
    dragging = true;
    dragStartY = "touches" in e ? e.touches[0].clientY : e.clientY;
    dragStartHeight = panelHeight;

    const onMove = (ev: MouseEvent | TouchEvent) => {
      if (!dragging) return;
      const y = "touches" in ev ? ev.touches[0].clientY : ev.clientY;
      const delta = dragStartY - y;
      panelHeight = Math.max(140, Math.min(640, dragStartHeight + delta));
    };
    const onUp = () => {
      dragging = false;
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      window.removeEventListener("touchmove", onMove);
      window.removeEventListener("touchend", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    window.addEventListener("touchmove", onMove);
    window.addEventListener("touchend", onUp);
  }

  function levelClass(level: LogLevel): string {
    switch (level) {
      case "error":
        return "text-red-400";
      case "warn":
        return "text-amber-400";
      case "info":
        return "text-neutral-200";
      default:
        return "text-neutral-400";
    }
  }

  function emptyMessage(): string {
    if (sliced.lines.length > 0 && visibleEntries.length === 0) {
      return locale.t("terminal.empty_filtered");
    }
    switch (activeTab) {
      case "comfyui":
        return locale.t("terminal.empty_comfyui");
      case "app":
        return locale.t("terminal.empty_app");
      case "console":
        return locale.t("terminal.empty_console");
    }
  }

  onMount(() => {
    startPolling();
  });

  onDestroy(() => {
    stopPolling();
  });
</script>

{#snippet body()}
  <!-- Header bar -->
  <div class="flex flex-wrap items-center gap-1.5 px-2.5 py-1.5 border-b border-neutral-800 bg-neutral-900 shrink-0">
    <!-- Tabs -->
    <button
      type="button"
      class="px-2.5 py-0.5 rounded text-[11px] transition-colors {activeTab === 'comfyui'
        ? 'bg-neutral-700 text-neutral-100'
        : 'text-neutral-500 hover:text-neutral-300'}"
      onclick={() => selectTab("comfyui")}
    >{locale.t("terminal.tab_comfyui")}</button>
    <button
      type="button"
      class="px-2.5 py-0.5 rounded text-[11px] transition-colors {activeTab === 'app'
        ? 'bg-neutral-700 text-neutral-100'
        : 'text-neutral-500 hover:text-neutral-300'}"
      onclick={() => selectTab("app")}
    >{locale.t("terminal.tab_app")}</button>
    <button
      type="button"
      class="px-2.5 py-0.5 rounded text-[11px] transition-colors {activeTab === 'console'
        ? 'bg-neutral-700 text-neutral-100'
        : 'text-neutral-500 hover:text-neutral-300'}"
      onclick={() => selectTab("console")}
    >{locale.t("terminal.tab_console")}</button>

    <!-- Errors-only toggle -->
    <button
      type="button"
      class="ml-1 px-2 py-0.5 rounded text-[10px] border transition-colors {errorsOnly
        ? 'border-red-500/60 bg-red-950/70 text-red-300'
        : 'border-neutral-700/80 text-neutral-400 hover:text-neutral-200 hover:border-neutral-600'}"
      onclick={() => { errorsOnly = !errorsOnly; }}
      aria-pressed={errorsOnly}
      title={locale.t("terminal.errors_only_title")}
    >{locale.t("terminal.errors_only")}</button>

    <!-- Filter input -->
    <input
      type="search"
      bind:value={searchQuery}
      placeholder={locale.t("terminal.filter_placeholder")}
      aria-label={locale.t("terminal.filter_placeholder")}
      class="w-28 sm:w-36 px-2 py-0.5 rounded border border-neutral-800 bg-neutral-950 text-[11px] text-neutral-200 placeholder:text-neutral-600 focus:outline-none focus:border-indigo-500"
    />

    <div class="flex-1"></div>

    <!-- Line count -->
    <span class="text-neutral-600 text-[10px] tabular-nums">{locale.t("common.lines", { count: String(visibleEntries.length) })}</span>

    <!-- Auto-scroll indicator / button -->
    <button
      type="button"
      class="px-1.5 py-0.5 rounded text-[10px] transition-colors {autoScroll
        ? 'text-indigo-400 hover:text-indigo-300'
        : 'text-neutral-500 hover:text-neutral-300'}"
      onclick={scrollToBottom}
      title={locale.t("terminal.scroll_bottom")}
    >{locale.t("terminal.auto_scroll")}</button>

    <!-- Copy -->
    <button
      type="button"
      class="px-1.5 py-0.5 rounded text-[10px] transition-colors {copied
        ? 'text-emerald-400'
        : 'text-neutral-500 hover:text-neutral-300'}"
      onclick={copyAll}
      title={locale.t("terminal.copy_all")}
    >{copied ? locale.t("terminal.copied_btn") : locale.t("terminal.copy_btn")}</button>

    <!-- Export -->
    <button
      type="button"
      class="px-1.5 py-0.5 rounded text-[10px] text-neutral-500 hover:text-neutral-300 transition-colors disabled:opacity-50"
      onclick={handleExport}
      disabled={exporting}
      title={locale.t("terminal.export_title")}
    >{locale.t("terminal.export_btn")}</button>

    <!-- Clear -->
    <button
      type="button"
      class="px-1.5 py-0.5 rounded text-[10px] text-neutral-500 hover:text-neutral-300 transition-colors"
      onclick={clearDisplay}
      title={locale.t("terminal.clear")}
    >{locale.t("terminal.clear_btn")}</button>

    <!-- Close -->
    <button
      type="button"
      class="ml-1 w-5 h-5 flex items-center justify-center rounded text-neutral-500 hover:text-neutral-200 hover:bg-neutral-700 transition-colors"
      onclick={onclose}
      title={locale.t("terminal.close")}
      aria-label={locale.t("terminal.close")}
    >
      <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none"
        stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
        <line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>
      </svg>
    </button>
  </div>

  <!-- Log lines -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="flex-1 min-h-0 overflow-y-auto overflow-x-auto px-3 py-1.5 leading-5"
    bind:this={logEl}
    onscroll={onScroll}
  >
    {#if visibleEntries.length === 0}
      <span class="text-neutral-600 italic">{emptyMessage()}</span>
    {:else}
      {#each visibleEntries as entry (entry.id)}
        <div class="whitespace-pre-wrap break-all {levelClass(entry.level)}">{entry.text}</div>
      {/each}
    {/if}
  </div>
{/snippet}

{#if mobile}
  <div use:portal class="fixed inset-0 z-[150] flex flex-col justify-end" role="presentation">
    <button
      type="button"
      class="absolute inset-0 h-full w-full cursor-default bg-black/60"
      tabindex="-1"
      aria-label={locale.t("common.close")}
      onclick={onclose}
    ></button>
    <div
      class="relative flex h-[78dvh] max-h-[85dvh] flex-col overflow-hidden rounded-t-2xl border-t border-neutral-700 bg-neutral-950 font-mono text-xs select-text pb-[env(safe-area-inset-bottom)] shadow-2xl"
      role="dialog"
      aria-modal="true"
      aria-label={locale.t("nav.logs")}
    >
      <div class="bottom-sheet-handle shrink-0"></div>
      {@render body()}
    </div>
  </div>
{:else}
  <div
    class="flex flex-col border border-neutral-800 bg-neutral-950 font-mono text-xs select-text md:rounded-2xl md:shadow-2xl md:shadow-black/30 overflow-hidden"
    style="height: {panelHeight}px; flex-shrink: 0;"
    role="region"
    aria-label={locale.t("nav.logs")}
  >
    <!-- Resize handle -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="relative h-1.5 bg-neutral-800 hover:bg-indigo-600/80 cursor-row-resize transition-colors shrink-0 flex items-center justify-center"
      onmousedown={onDragStart}
      ontouchstart={onDragStart}
    ></div>

    {@render body()}
  </div>
{/if}
