<script lang="ts">
  import { untrack } from "svelte";
  import { locale } from "../../stores/locale.svelte.js";
  import { modelCategories, type ModelCategoryTarget } from "../../stores/modelCategories.svelte.js";
  import { categoryContrastText } from "../../utils/modelCategorySearch.js";
  import { formatUsd } from "../../utils/openrouterUi.js";
  import { portal } from "../../utils/portal.js";
  import CategoryAssignPopover, { type CategoryAssignItem } from "./CategoryAssignPopover.svelte";
  import {
    countByTab,
    extractLocalFolders,
    filterModelEntries,
    groupEntriesBySource,
    resolveQuickEntries,
    type ModelPickerCategoryFilter,
    type ModelPickerEntry,
    type ModelPickerSource,
    type ModelPickerTab,
  } from "../../utils/modelPicker.js";

  interface Props {
    entries: ModelPickerEntry[];
    selectedKey: string | null;
    pinnedKeys: string[];
    recentKeys: string[];
    comfyBalanceUsd?: number | null;
    waitingForComfyUi?: boolean;
    remoteServer?: boolean;
    onselect: (entry: ModelPickerEntry) => void;
    ontogglepin: (key: string) => void;
    onclose: () => void;
  }

  let {
    entries,
    selectedKey,
    pinnedKeys,
    recentKeys,
    comfyBalanceUsd = null,
    waitingForComfyUi = false,
    remoteServer = false,
    onselect,
    ontogglepin,
    onclose,
  }: Props = $props();

  let search = $state("");
  let activeTab = $state<ModelPickerTab>("all");
  let folderFilter = $state<string | null>(null);
  let selectedCategoryIds = $state<string[]>([]);
  let uncategorizedOnly = $state(false);
  let assignTarget = $state<{
    items: CategoryAssignItem[];
    x: number;
    y: number;
    anchorRect?: { left: number; top: number; right: number; bottom: number };
  } | null>(null);
  let highlightedIndex = $state(-1);
  let listBodyEl = $state<HTMLDivElement | null>(null);

  const activeCategoryIds = $derived(
    selectedCategoryIds.filter((id) => modelCategories.categories.some((c) => c.id === id)),
  );

  const categoryFilter = $derived<ModelPickerCategoryFilter>({
    categories: modelCategories.categories,
    assignments: modelCategories.assignments,
    activeCategoryIds,
    uncategorizedOnly,
  });

  const localCategoryTargets = $derived<ModelCategoryTarget[]>(
    entries
      .filter((e): e is ModelPickerEntry & { categoryKind: "checkpoint" | "diffusion"; categoryFilename: string } =>
        Boolean(e.categoryKind && e.categoryFilename),
      )
      .map((e) => ({ kind: e.categoryKind, filename: e.categoryFilename })),
  );

  const categoryCounts = $derived(modelCategories.countsForItems(localCategoryTargets));

  function toggleCategoryFilter(categoryId: string) {
    uncategorizedOnly = false;
    if (selectedCategoryIds.includes(categoryId)) {
      selectedCategoryIds = selectedCategoryIds.filter((id) => id !== categoryId);
    } else {
      selectedCategoryIds = [...selectedCategoryIds, categoryId];
    }
  }

  const counts = $derived(countByTab(entries, search, categoryFilter));
  const localFolders = $derived(extractLocalFolders(entries));

  const tabDefinitions: { id: ModelPickerTab; labelKey: string }[] = [
    { id: "all", labelKey: "generation.model.tab_all" },
    { id: "local", labelKey: "generation.model.tab_local" },
    { id: "download", labelKey: "generation.model.tab_download" },
    { id: "comfy", labelKey: "generation.model.tab_comfy" },
    { id: "novelai", labelKey: "generation.model.tab_novelai" },
  ];

  const availableTabs = $derived(
    tabDefinitions.filter((t) => {
      if (t.id === "all" || t.id === "local") return true;
      return entries.some((e) => e.source === t.id);
    }),
  );

  $effect(() => {
    if (activeTab !== "local" && folderFilter !== null) {
      folderFilter = null;
    }
  });

  const filteredEntries = $derived(
    filterModelEntries(entries, activeTab, search, folderFilter, categoryFilter),
  );

  const groupedSections = $derived(
    activeTab === "all" ? groupEntriesBySource(filteredEntries) : [],
  );

  const visibleFlat = $derived(
    activeTab === "all"
      ? groupedSections.flatMap((g) => g.items)
      : filteredEntries,
  );

  const indexByKey = $derived(new Map(visibleFlat.map((e, i) => [e.key, i])));

  const pinSet = $derived(new Set(pinnedKeys));

  const quickEntries = $derived(
    activeTab === "all" && search.trim() === "" && activeCategoryIds.length === 0 && !uncategorizedOnly
      ? resolveQuickEntries(entries, pinnedKeys, recentKeys, 5)
      : { pinned: [] as ModelPickerEntry[], recent: [] as ModelPickerEntry[] },
  );

  const showQuickStrip = $derived(
    quickEntries.pinned.length > 0 || quickEntries.recent.length > 0,
  );

  $effect(() => {
    const q = search.trim();
    const flat = visibleFlat;
    untrack(() => {
      if (flat.length === 0) {
        highlightedIndex = -1;
        return;
      }
      if (q) {
        highlightedIndex = 0;
        return;
      }
      const sel = selectedKey ? flat.findIndex((e) => e.key === selectedKey) : -1;
      highlightedIndex = sel >= 0 ? sel : -1;
    });
  });

  function sourceLabel(source: ModelPickerSource): string {
    return locale.t(`generation.model.tab_${source}`);
  }

  function downloadStatusHint(entry: ModelPickerEntry): string | null {
    if (entry.localOnly) return locale.t("generation.model.local_unavailable");
    if (waitingForComfyUi) return locale.t("generation.model.waiting_comfyui_short");
    if (remoteServer) return locale.t("generation.model.unavailable_server");
    return null;
  }

  function pickEntry(entry: ModelPickerEntry) {
    onselect(entry);
    onclose();
  }

  function autofocus(node: HTMLInputElement) {
    queueMicrotask(() => node.focus());
  }

  function scrollHighlightedIntoView(idx: number) {
    const el = listBodyEl?.querySelector<HTMLElement>(`[data-picker-idx="${idx}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }

  $effect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (assignTarget || modelCategories.modalOpen) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        onclose();
        return;
      }
      if (e.key === "ArrowDown") {
        if (visibleFlat.length === 0) return;
        e.preventDefault();
        highlightedIndex =
          highlightedIndex < 0 ? 0 : (highlightedIndex + 1) % visibleFlat.length;
        scrollHighlightedIntoView(highlightedIndex);
        return;
      }
      if (e.key === "ArrowUp") {
        if (visibleFlat.length === 0) return;
        e.preventDefault();
        highlightedIndex =
          highlightedIndex <= 0 ? visibleFlat.length - 1 : highlightedIndex - 1;
        scrollHighlightedIntoView(highlightedIndex);
        return;
      }
      if (e.key === "Enter") {
        const active = document.activeElement;
        if (
          active instanceof HTMLElement &&
          (active.dataset.pinBtn === "true" || active.dataset.catBtn === "true")
        ) {
          return;
        }
        const idx =
          highlightedIndex >= 0 && highlightedIndex < visibleFlat.length
            ? highlightedIndex
            : search.trim() && visibleFlat.length > 0
              ? 0
              : -1;
        if (idx >= 0) {
          e.preventDefault();
          e.stopImmediatePropagation();
          pickEntry(visibleFlat[idx]);
        }
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  });
</script>

{#snippet modelCard(entry: ModelPickerEntry)}
  {@const isSelected = entry.key === selectedKey}
  {@const idx = indexByKey.get(entry.key) ?? -1}
  {@const isHighlighted = idx >= 0 && idx === highlightedIndex}
  {@const isPinned = pinSet.has(entry.key)}
  {@const dlHint = entry.source === "download" ? downloadStatusHint(entry) : null}
  {@const entryCategories = entry.categoryKind && entry.categoryFilename
    ? modelCategories.categoriesFor(entry.categoryKind, entry.categoryFilename)
    : []}
  <div
    role="group"
    class="group flex items-stretch rounded-lg border transition-colors {isSelected
      ? 'border-indigo-500 bg-indigo-500/15'
      : isHighlighted
        ? 'border-indigo-500/70 bg-neutral-800/90'
        : 'border-neutral-800 bg-neutral-950/60 hover:border-neutral-600 hover:bg-neutral-800/70'}"
    oncontextmenu={(e) => {
      if (!entry.categoryKind || !entry.categoryFilename) return;
      e.preventDefault();
      e.stopPropagation();
      assignTarget = {
        items: [{ kind: entry.categoryKind, filename: entry.categoryFilename, label: entry.label }],
        x: e.clientX,
        y: e.clientY,
      };
    }}
  >
    <button
      type="button"
      data-selected={isSelected ? "true" : undefined}
      data-picker-idx={idx}
      class="flex min-w-0 flex-1 flex-col justify-center px-2.5 py-2 text-left cursor-pointer"
      onclick={() => pickEntry(entry)}
      title={entry.value}
    >
      <div class="flex items-center gap-1.5 min-w-0">
        <span class="truncate text-xs font-medium {isSelected ? 'text-indigo-100' : 'text-neutral-100'}">
          {entry.label}
        </span>
        {#if isSelected}
          <span class="shrink-0 text-[11px] font-semibold text-indigo-300">✓</span>
        {/if}
      </div>

      {#if entry.source === "local" && (entry.folder || entry.isDiffusion || entryCategories.length > 0)}
        <div class="mt-1 flex flex-wrap items-center gap-1">
          {#if entry.folder}
            <span class="truncate max-w-44 rounded bg-neutral-800 px-1.5 py-px text-[10px] text-neutral-400">
              {entry.folder}
            </span>
          {/if}
          {#if entry.isDiffusion}
            <span class="rounded border border-neutral-700 bg-neutral-800/70 px-1 py-px text-[9px] uppercase tracking-wide text-neutral-300">
              {locale.t("generation.model.picker_split_badge")}
            </span>
          {/if}
          {#each entryCategories as cat (cat.id)}
            <span
              class="inline-flex max-w-32 items-center truncate rounded-full px-1.5 py-px text-[9px] font-medium leading-tight"
              style="background-color: {cat.color}; color: {categoryContrastText(cat.color)};"
              title={cat.name}
            >
              {cat.name}
            </span>
          {/each}
        </div>
      {:else if entry.source === "download"}
        <div class="mt-1 flex flex-wrap items-center gap-1">
          {#if !dlHint}
            <span class="rounded border border-indigo-500/30 bg-indigo-500/10 px-1.5 py-px text-[10px] text-indigo-300">
              ⬇ {entry.size ?? ""}
            </span>
          {:else if entry.size}
            <span class="rounded bg-neutral-800 px-1.5 py-px text-[10px] text-neutral-400">
              {entry.size}
            </span>
          {/if}
          {#if entry.gateHint}
            <span class="rounded border border-emerald-500/40 bg-emerald-500/10 px-1 py-px text-[9px] uppercase tracking-wide text-emerald-300">
              {entry.gateHint}
            </span>
          {/if}
          {#if dlHint}
            <span class="text-[10px] text-amber-300">{dlHint}</span>
          {/if}
          {#if entry.noticeKey}
            <span class="text-[10px] text-amber-300/90">{locale.t(entry.noticeKey)}</span>
          {/if}
        </div>
      {:else if entry.source === "comfy"}
        <div class="mt-1 flex flex-wrap items-center gap-1">
          {#if activeTab === "all"}
            <span class="rounded border border-indigo-500/40 bg-indigo-500/10 px-1 py-px text-[9px] uppercase tracking-wide text-indigo-300">
              {locale.t("generation.comfy_partner.badge")}
            </span>
          {/if}
          {#if entry.supportsEdit}
            <span class="rounded border border-sky-500/40 bg-sky-500/10 px-1 py-px text-[9px] uppercase tracking-wide text-sky-300">
              {locale.t("generation.model.picker_edit_badge")}
            </span>
          {/if}
          {#if entry.beta}
            <span class="rounded border border-amber-500/40 bg-amber-500/10 px-1 py-px text-[9px] uppercase tracking-wide text-amber-300">
              {locale.t("generation.model.picker_beta_badge")}
            </span>
          {/if}
          {#if entry.costLabel}
            <span class="rounded bg-neutral-800 px-1.5 py-px font-mono text-[10px] text-neutral-300">
              {entry.costLabel}
            </span>
          {/if}
        </div>
      {:else if entry.source === "novelai"}
        {#if entry.adult || activeTab === "all"}
          <div class="mt-1 flex flex-wrap items-center gap-1">
            {#if entry.adult}
              <span class="rounded-full border border-rose-500/40 bg-rose-500/10 px-1.5 py-px text-[9px] font-semibold leading-none text-rose-300">
                {locale.t("generation.model.adult_badge")}
              </span>
            {/if}
            {#if activeTab === "all"}
              <span class="rounded border border-teal-500/40 bg-teal-500/10 px-1 py-px text-[9px] uppercase tracking-wide text-teal-300">
                {locale.t("generation.model.cloud_badge")}
              </span>
            {/if}
          </div>
        {/if}
      {/if}
    </button>

    {#if entry.categoryKind && entry.categoryFilename}
      {@const catKind = entry.categoryKind}
      {@const catFile = entry.categoryFilename}
      <button
        type="button"
        data-cat-btn="true"
        aria-label={locale.t("model_categories.set_categories")}
        title={locale.t("model_categories.set_categories")}
        onclick={(e) => {
          e.stopPropagation();
          const rect = e.currentTarget.getBoundingClientRect();
          assignTarget = {
            items: [{ kind: catKind, filename: catFile, label: entry.label }],
            x: rect.left,
            y: rect.bottom + 4,
            anchorRect: {
              left: rect.left,
              top: rect.top,
              right: rect.right,
              bottom: rect.bottom,
            },
          };
        }}
        class="flex shrink-0 items-center justify-center px-1.5 text-xs transition-colors cursor-pointer {entryCategories.length > 0
          ? 'text-indigo-300 hover:text-indigo-200'
          : 'text-neutral-600 opacity-0 group-hover:opacity-100 focus:opacity-100 hover:text-neutral-300'}"
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z"/><circle cx="7.5" cy="7.5" r=".5" fill="currentColor"/>
        </svg>
      </button>
    {/if}

    <button
      type="button"
      data-pin-btn="true"
      aria-pressed={isPinned}
      aria-label={locale.t(isPinned ? "generation.model.picker_unpin" : "generation.model.picker_pin")}
      title={locale.t(isPinned ? "generation.model.picker_unpin" : "generation.model.picker_pin")}
      onclick={() => ontogglepin(entry.key)}
      class="flex shrink-0 items-center justify-center px-2 text-xs transition-colors cursor-pointer {isPinned
        ? 'text-amber-300 hover:text-amber-200'
        : 'text-neutral-600 opacity-0 group-hover:opacity-100 focus:opacity-100 hover:text-neutral-300'}"
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="h-3.5 w-3.5"
        viewBox="0 0 24 24"
        fill={isPinned ? "currentColor" : "none"}
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
      >
        <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>
      </svg>
    </button>
  </div>
{/snippet}

<div
  use:portal
  data-modal-open
  class="fixed inset-0 z-220 flex items-end sm:items-center justify-center bg-black/75 backdrop-blur-xs sm:p-4"
  role="dialog"
  aria-modal="true"
  aria-label={locale.t("generation.model.picker_title")}
>
  <button
    type="button"
    class="absolute inset-0 h-full w-full cursor-default"
    aria-label={locale.t("common.close")}
    onclick={onclose}
  ></button>

  <div
    class="relative z-10 flex max-h-[88vh] sm:max-h-[82vh] w-full sm:max-w-3xl flex-col overflow-hidden rounded-t-2xl sm:rounded-xl border border-neutral-700 bg-neutral-900 shadow-2xl"
  >
    <div class="flex items-center justify-between gap-2 border-b border-neutral-800 px-4 py-2.5">
      <div class="flex min-w-0 items-center gap-2">
        <h3 class="truncate text-sm font-semibold text-neutral-100">
          {locale.t("generation.model.picker_title")}
        </h3>
        <span class="shrink-0 rounded bg-neutral-800 px-1.5 py-0.5 text-[10px] tabular-nums text-neutral-400">
          {counts[activeTab]}
        </span>
      </div>
      <div class="flex items-center gap-2">
        {#if comfyBalanceUsd !== null && counts.comfy > 0}
          <span class="rounded border border-indigo-500/30 bg-indigo-500/10 px-2 py-0.5 font-mono text-[11px] text-indigo-200">
            {locale.t("generation.video.comfy_balance", { amount: formatUsd(comfyBalanceUsd) })}
          </span>
        {/if}
        <button
          type="button"
          class="flex h-7 w-7 items-center justify-center rounded-lg text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100 cursor-pointer"
          title={locale.t("common.close")}
          aria-label={locale.t("common.close")}
          onclick={onclose}
        >✕</button>
      </div>
    </div>

    <div class="border-b border-neutral-800 px-4 py-2.5 space-y-2">
      <div class="relative flex items-center">
        <input
          type="text"
          bind:value={search}
          use:autofocus
          placeholder={locale.t("generation.model.search_placeholder")}
          aria-label={locale.t("generation.model.search_placeholder")}
          title={locale.t("model_categories.search_hint")}
          class="w-full rounded-lg border border-neutral-700 bg-neutral-950 pl-3 pr-8 py-1.5 text-xs text-neutral-100 placeholder:text-neutral-500 focus:border-indigo-500 focus:outline-none"
        />
        {#if search}
          <button
            type="button"
            class="absolute right-1.5 flex h-5 w-5 items-center justify-center rounded text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200 cursor-pointer"
            aria-label={locale.t("common.close")}
            onclick={() => { search = ""; }}
          >✕</button>
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-1.5" role="tablist">
        {#each availableTabs as tab (tab.id)}
          {@const selected = activeTab === tab.id}
          <button
            type="button"
            role="tab"
            aria-selected={selected}
            onclick={() => { activeTab = tab.id; }}
            class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs transition-colors cursor-pointer {selected
              ? 'border-indigo-500 bg-indigo-500/20 text-indigo-100 font-medium'
              : 'border-neutral-800 bg-neutral-950/60 text-neutral-400 hover:border-neutral-600 hover:text-neutral-200'}"
          >
            <span>{locale.t(tab.labelKey)}</span>
            <span class="rounded-full bg-black/25 px-1.5 py-px text-[10px] tabular-nums">
              {counts[tab.id]}
            </span>
          </button>
        {/each}
      </div>

      {#if activeTab === "local" && localFolders.length >= 2}
        <div class="flex flex-wrap items-center gap-1 pt-0.5">
          <button
            type="button"
            onclick={() => { folderFilter = null; }}
            class="rounded-md border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {folderFilter === null
              ? 'border-indigo-500/70 bg-indigo-500/15 text-indigo-200'
              : 'border-neutral-800 bg-neutral-950/60 text-neutral-400 hover:border-neutral-600'}"
          >
            {locale.t("generation.model.picker_all_folders")}
          </button>
          {#each localFolders as folder (folder)}
            <button
              type="button"
              onclick={() => { folderFilter = folder; }}
              class="rounded-md border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {folderFilter === folder
                ? 'border-indigo-500/70 bg-indigo-500/15 text-indigo-200'
                : 'border-neutral-800 bg-neutral-950/60 text-neutral-400 hover:border-neutral-600'}"
            >
              {folder}
            </button>
          {/each}
        </div>
      {/if}

      <div class="flex flex-wrap items-center gap-1 pt-0.5">
        <button
          type="button"
          onclick={() => { selectedCategoryIds = []; uncategorizedOnly = false; }}
          class="rounded-full border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {activeCategoryIds.length === 0 && !uncategorizedOnly
            ? 'border-indigo-500 bg-indigo-500/20 text-indigo-100 font-medium'
            : 'border-neutral-800 bg-neutral-950/60 text-neutral-400 hover:border-neutral-600 hover:text-neutral-200'}"
        >
          {locale.t("model_categories.filter_all")}
        </button>
        {#each modelCategories.categories as cat (cat.id)}
          {@const active = activeCategoryIds.includes(cat.id)}
          {@const count = categoryCounts.byCategory[cat.id] ?? 0}
          <button
            type="button"
            onclick={() => toggleCategoryFilter(cat.id)}
            title={cat.name}
            class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {active
              ? 'font-medium'
              : 'border-neutral-800 bg-neutral-950/60 text-neutral-300 hover:border-neutral-600'}"
            style={active ? `background-color: ${cat.color}; border-color: ${cat.color}; color: ${categoryContrastText(cat.color)};` : ''}
          >
            {#if !active}
              <span class="h-2 w-2 shrink-0 rounded-full" style="background-color: {cat.color};" aria-hidden="true"></span>
            {/if}
            <span class="max-w-32 truncate">{cat.name}</span>
            <span class="tabular-nums opacity-75">{count}</span>
          </button>
        {/each}
        {#if modelCategories.categories.length > 0}
          <button
            type="button"
            onclick={() => { uncategorizedOnly = !uncategorizedOnly; if (uncategorizedOnly) selectedCategoryIds = []; }}
            class="rounded-full border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {uncategorizedOnly
              ? 'border-indigo-500 bg-indigo-500/20 text-indigo-100 font-medium'
              : 'border-neutral-800 bg-neutral-950/60 text-neutral-400 hover:border-neutral-600 hover:text-neutral-200'}"
          >
            {locale.t("model_categories.filter_uncategorized")}
            <span class="ml-0.5 tabular-nums opacity-75">{categoryCounts.uncategorized}</span>
          </button>
        {/if}
        <button
          type="button"
          onclick={() => modelCategories.openModal()}
          title={locale.t("model_categories.manage_tip")}
          class="ml-auto rounded-full border border-neutral-800 bg-neutral-950/60 px-2 py-0.5 text-[10px] text-indigo-300 transition-colors hover:border-indigo-500/60 hover:text-indigo-200 cursor-pointer"
        >
          + {locale.t("model_categories.manage")}
        </button>
      </div>
    </div>

    {#if showQuickStrip}
      <div class="border-b border-neutral-800 bg-neutral-950/40 px-4 py-2 space-y-1.5">
        {#if quickEntries.pinned.length > 0}
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="text-[10px] uppercase tracking-wide text-amber-300/90 mr-0.5">
              {locale.t("generation.model.picker_pinned")}
            </span>
            {#each quickEntries.pinned as item (item.key)}
              <button
                type="button"
                onclick={() => pickEntry(item)}
                class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] transition-colors cursor-pointer {item.key === selectedKey
                  ? 'border-indigo-500 bg-indigo-500/20 text-indigo-100'
                  : 'border-neutral-700 bg-neutral-800/70 text-neutral-200 hover:border-neutral-500'}"
              >
                <span class="text-amber-300">★</span>
                <span class="max-w-44 truncate">{item.label}</span>
              </button>
            {/each}
          </div>
        {/if}
        {#if quickEntries.recent.length > 0}
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="text-[10px] uppercase tracking-wide text-neutral-500 mr-0.5">
              {locale.t("generation.model.picker_recent")}
            </span>
            {#each quickEntries.recent as item (item.key)}
              <button
                type="button"
                onclick={() => pickEntry(item)}
                class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] transition-colors cursor-pointer {item.key === selectedKey
                  ? 'border-indigo-500 bg-indigo-500/20 text-indigo-100'
                  : 'border-neutral-800 bg-neutral-900 text-neutral-300 hover:border-neutral-600'}"
              >
                <span class="max-w-44 truncate">{item.label}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <div bind:this={listBodyEl} class="min-h-0 flex-1 overflow-y-auto p-3 space-y-4">
      {#if visibleFlat.length === 0}
        <p class="py-8 text-center text-xs text-neutral-500">
          {locale.t("generation.model.picker_no_results")}
        </p>
      {:else if activeTab === "all"}
        {#each groupedSections as group (group.source)}
          <section class="space-y-1.5">
            <div class="flex items-center justify-between gap-2 px-0.5">
              <button
                type="button"
                onclick={() => { activeTab = group.source; }}
                class="inline-flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wide text-neutral-400 hover:text-neutral-200 transition-colors cursor-pointer"
              >
                <span>{sourceLabel(group.source)}</span>
                <span class="rounded bg-neutral-800 px-1.5 py-px text-[10px] font-normal tabular-nums text-neutral-400">
                  {group.items.length}
                </span>
              </button>
            </div>
            <div class="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
              {#each group.items as entry (entry.key)}
                {@render modelCard(entry)}
              {/each}
            </div>
          </section>
        {/each}
      {:else}
        <div class="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
          {#each filteredEntries as entry (entry.key)}
            {@render modelCard(entry)}
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>

{#if assignTarget}
  <CategoryAssignPopover
    items={assignTarget.items}
    x={assignTarget.x}
    y={assignTarget.y}
    anchorRect={assignTarget.anchorRect}
    onclose={() => { assignTarget = null; }}
  />
{/if}
