<script lang="ts">
  import { onMount } from "svelte";
  import {
    downloadModel,
    getConfig,
    getModelInstallDirs,
    hasHfToken,
    listHuggingfaceRepoFiles,
    searchHuggingfaceModels,
    setHfToken,
    type HfModelSummary,
    type HfRepoFile,
    type HfRepoTree,
    type HfSortOption,
    type ModelInstallDir,
  } from "../../utils/api.js";
  import {
    buildHfFolderTree,
    collectTreeFolderPaths,
    extractHfRepoIdFromUrl,
    formatBytes,
    parseHfInput,
    totalSelectedBytes,
    type HfTreeNode,
  } from "../../utils/huggingface.js";
  import { models } from "../../stores/models.svelte.js";
  import { downloads } from "../../stores/downloads.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { keyEnv, toStoredKey } from "../../stores/keyEnv.svelte.js";
  import { portal } from "../../utils/portal.js";
  import KeyEnvToggle from "../settings/KeyEnvToggle.svelte";
  import InfoTip from "../ui/InfoTip.svelte";

  export interface HfQuickLinkItem {
    label: string;
    url: string;
    filename: string;
    category: string;
    sha256?: string;
  }

  interface Props {
    targetWorkerId: number | null;
    targetIsRemote: boolean;
    quickLinks: readonly HfQuickLinkItem[];
    onUseQuickLink: (item: HfQuickLinkItem) => void;
  }

  let { targetWorkerId, targetIsRemote, quickLinks, onUseQuickLink }: Props = $props();

  const HF_CATEGORIES = $derived([
    { value: "checkpoints", label: locale.t("modelhub.filter.checkpoint") },
    { value: "diffusion_models", label: locale.t("generation.model.diffusion_model") },
    { value: "text_encoders", label: locale.t("modelhub.filter.text_encoder") },
    { value: "vae", label: locale.t("modelhub.filter.vae") },
    { value: "loras", label: locale.t("modelhub.filter.lora") },
    { value: "controlnet", label: locale.t("modelhub.filter.controlnet") },
    { value: "upscale_models", label: locale.t("modelhub.filter.upscaler") },
    { value: "model_patches", label: locale.t("modelhub.filter.model_patches") },
  ]);

  const SORT_OPTIONS = $derived<Array<{ value: HfSortOption; label: string }>>([
    { value: "downloads", label: locale.t("modelhub.hf.sort_downloads") },
    { value: "likes", label: locale.t("modelhub.hf.sort_likes") },
    { value: "lastModified", label: locale.t("modelhub.hf.sort_recent") },
    { value: "trendingScore", label: locale.t("modelhub.hf.sort_trending") },
  ]);

  let searchInput = $state("");
  let sort = $state<HfSortOption>("downloads");
  let searching = $state(false);
  let searchError = $state<string | null>(null);
  let searchResults = $state<HfModelSummary[]>([]);
  let hasSearched = $state(false);
  let searchSeq = 0;

  let loadingRepo = $state(false);
  let repoError = $state<string | null>(null);
  let repoErrorGated = $state(false);
  let lastRepoInput = $state("");
  let revisionInput = $state("main");
  let repoTree = $state<HfRepoTree | null>(null);
  let repoSeq = 0;

  let viewMode = $state<"list" | "tree">("list");
  let modelFilesOnly = $state(true);
  let selectedPaths = $state<Set<string>>(new Set());
  let categoryOverrides = $state<Record<string, string>>({});
  let expandedFolders = $state<Set<string>>(new Set());

  let downloadingBatch = $state(false);
  let batchStatus = $state<string | null>(null);
  let batchError = $state<string | null>(null);

  // HF token state (stored server-side only; never read back in plaintext).
  let tokenConfigured = $state(false);
  let tokenEnvActive = $state(false);
  let tokenModalOpen = $state(false);
  let inlineTokenOpen = $state(false);
  let tokenDraft = $state("");
  let tokenEnvMode = $state(false);
  let tokenSaving = $state(false);
  let tokenError = $state<string | null>(null);
  let tokenSavedNotice = $state(false);

  // Directory picker state when multiple model directories exist for a category.
  let dirPickerOpen = $state(false);
  let dirPickerDirs = $state<ModelInstallDir[]>([]);
  let dirPickerCategory = $state("");
  let dirPickerResolve = $state<((dir: string | null) => void) | null>(null);

  let searchDebounceTimer: ReturnType<typeof setTimeout> | null = null;

  const parsedInput = $derived(parseHfInput(searchInput));
  const showDefaultQuickLinks = $derived(
    !repoTree &&
      !loadingRepo &&
      !repoError &&
      !searching &&
      !hasSearched &&
      parsedInput.kind === "empty",
  );

  const displayedFiles = $derived.by(() => {
    const files = repoTree?.files ?? [];
    return modelFilesOnly ? files.filter((f) => f.is_model_file) : files;
  });

  const folderTree = $derived(buildHfFolderTree(displayedFiles));

  const selectedBytes = $derived(
    repoTree ? totalSelectedBytes(repoTree.files, selectedPaths) : 0,
  );

  const selectedDownloadableFiles = $derived.by(() => {
    const files = repoTree?.files ?? [];
    return files.filter((f) => f.is_model_file && selectedPaths.has(f.path));
  });

  function formatCount(value: number): string {
    return new Intl.NumberFormat().format(value ?? 0);
  }

  function fileCategory(file: HfRepoFile): string {
    return categoryOverrides[file.path] ?? file.suggested_category;
  }

  function setFileCategory(path: string, category: string) {
    categoryOverrides = { ...categoryOverrides, [path]: category };
  }

  function toggleFileSelection(file: HfRepoFile) {
    if (!file.is_model_file) return;
    const next = new Set(selectedPaths);
    if (next.has(file.path)) {
      next.delete(file.path);
    } else {
      next.add(file.path);
    }
    selectedPaths = next;
  }

  function selectAllMissing() {
    if (!repoTree) return;
    const next = new Set<string>();
    for (const file of repoTree.files) {
      if (file.is_model_file && !file.already_installed) {
        next.add(file.path);
      }
    }
    selectedPaths = next;
  }

  function clearSelection() {
    selectedPaths = new Set();
  }

  function toggleFolderExpanded(path: string) {
    const next = new Set(expandedFolders);
    if (next.has(path)) {
      next.delete(path);
    } else {
      next.add(path);
    }
    expandedFolders = next;
  }

  function expandAllFolders() {
    expandedFolders = new Set(collectTreeFolderPaths(folderTree));
  }

  function collapseAllFolders() {
    expandedFolders = new Set();
  }

  async function refreshTokenStatus() {
    try {
      const [hasTok, cfg] = await Promise.all([hasHfToken(), getConfig()]);
      tokenEnvActive = hasTok;
      tokenConfigured = Boolean(cfg.hf_token_configured || hasTok);
    } catch {
      // Non-fatal; token UI remains usable.
    }
  }

  async function saveToken(rawValue: string) {
    const stored = toStoredKey(rawValue, tokenEnvMode);
    tokenSaving = true;
    tokenError = null;
    tokenSavedNotice = false;
    try {
      const configured = await setHfToken(stored);
      tokenDraft = "";
      tokenEnvMode = false;
      await keyEnv.refresh();
      await refreshTokenStatus();
      if (!configured) {
        tokenConfigured = tokenEnvActive;
      }
      tokenSavedNotice = true;
      setTimeout(() => {
        tokenSavedNotice = false;
      }, 1500);
      tokenModalOpen = false;
      inlineTokenOpen = false;

      if (lastRepoInput) {
        await openRepo(lastRepoInput, revisionInput.trim() || undefined);
      }
    } catch (e) {
      tokenError = e instanceof Error ? e.message : String(e);
    } finally {
      tokenSaving = false;
    }
  }

  async function runSearch(queryText: string) {
    const seq = ++searchSeq;
    searching = true;
    searchError = null;
    hasSearched = true;
    repoTree = null;
    repoError = null;
    repoErrorGated = false;
    try {
      const res = await searchHuggingfaceModels(queryText, sort, 24);
      if (seq !== searchSeq) return;
      searchResults = res;
    } catch (e) {
      if (seq !== searchSeq) return;
      searchError = e instanceof Error ? e.message : String(e);
      searchResults = [];
    } finally {
      if (seq === searchSeq) {
        searching = false;
      }
    }
  }

  function isAuthErrorMessage(msg: string): boolean {
    return /\(401\)|\(403\)|gated|private/i.test(msg);
  }

  async function openRepo(repoInput: string, revision?: string) {
    const seq = ++repoSeq;
    loadingRepo = true;
    repoError = null;
    repoErrorGated = false;
    batchStatus = null;
    batchError = null;
    lastRepoInput = repoInput;

    try {
      const tree = await listHuggingfaceRepoFiles(repoInput, revision);
      if (seq !== repoSeq) return;
      repoTree = tree;
      revisionInput = tree.revision;
      lastRepoInput = tree.repo_id;
      tokenEnvActive = tree.has_hf_token;
      if (tree.has_hf_token) tokenConfigured = true;

      const overrides: Record<string, string> = {};
      const nextSelected = new Set<string>();
      for (const file of tree.files) {
        overrides[file.path] = file.suggested_category;
        if (
          tree.highlighted_file &&
          file.path === tree.highlighted_file &&
          file.is_model_file &&
          !file.already_installed
        ) {
          nextSelected.add(file.path);
        }
      }
      categoryOverrides = overrides;
      selectedPaths = nextSelected;
      expandedFolders = new Set(collectTreeFolderPaths(buildHfFolderTree(tree.files)));
    } catch (e) {
      if (seq !== repoSeq) return;
      const msg = e instanceof Error ? e.message : String(e);
      repoError = msg;
      repoErrorGated = isAuthErrorMessage(msg);
      repoTree = null;
    } finally {
      if (seq === repoSeq) {
        loadingRepo = false;
      }
    }
  }

  function handleSubmitInput() {
    if (searchDebounceTimer) {
      clearTimeout(searchDebounceTimer);
      searchDebounceTimer = null;
    }
    const parsed = parseHfInput(searchInput);
    if (parsed.kind === "empty") {
      void runSearch("");
      return;
    }
    if (parsed.kind === "repo") {
      void openRepo(parsed.repoInput);
      return;
    }
    void runSearch(parsed.query);
  }

  function handleSearchInputChange() {
    if (searchDebounceTimer) clearTimeout(searchDebounceTimer);
    const parsed = parseHfInput(searchInput);
    if (parsed.kind === "empty") {
      repoError = null;
      repoErrorGated = false;
      if (!repoTree) {
        searchResults = [];
        hasSearched = false;
        searchError = null;
      }
      return;
    }
    if (parsed.kind === "repo") {
      // Do not hit API mid-typing for owner/repo until paused or Enter/clicked.
      searchDebounceTimer = setTimeout(() => {
        void openRepo(parsed.repoInput);
      }, 600);
      return;
    }
    searchDebounceTimer = setTimeout(() => {
      void runSearch(parsed.query);
    }, 450);
  }

  function handleSortChange() {
    if (!repoTree && hasSearched) {
      const parsed = parseHfInput(searchInput);
      void runSearch(parsed.kind === "search" ? parsed.query : "");
    }
  }

  function backToResults() {
    repoTree = null;
    repoError = null;
    repoErrorGated = false;
    batchStatus = null;
    batchError = null;
  }

  function resetToQuickLinks() {
    searchInput = "";
    searchResults = [];
    hasSearched = false;
    searchError = null;
    repoTree = null;
    repoError = null;
    repoErrorGated = false;
    batchStatus = null;
    batchError = null;
  }

  async function pickInstallDir(category: string): Promise<string | null> {
    const dirs = await getModelInstallDirs(category);
    if (dirs.length <= 1) {
      return dirs[0]?.path ?? null;
    }
    return new Promise((resolve) => {
      dirPickerDirs = dirs;
      dirPickerCategory = category;
      dirPickerOpen = true;
      dirPickerResolve = resolve;
    });
  }

  function confirmDirPick(path: string | null) {
    dirPickerOpen = false;
    dirPickerResolve?.(path);
    dirPickerResolve = null;
  }

  async function downloadSelected() {
    if (downloadingBatch || selectedDownloadableFiles.length === 0) return;
    batchStatus = null;
    batchError = null;

    const remoteWorkerId = targetIsRemote ? targetWorkerId : null;
    const resolvedDirs = new Map<string, string | undefined>();
    if (remoteWorkerId == null) {
      for (const file of selectedDownloadableFiles) {
        const cat = fileCategory(file);
        if (!resolvedDirs.has(cat)) {
          const picked = await pickInstallDir(cat);
          if (!picked) return;
          resolvedDirs.set(cat, picked);
        }
      }
    }

    downloadingBatch = true;
    let downloadedCount = 0;
    let skippedCount = 0;
    const completedPaths = new Set<string>();

    try {
      for (const file of selectedDownloadableFiles) {
        const cat = fileCategory(file);
        const installDir = remoteWorkerId != null ? undefined : resolvedDirs.get(cat);
        const targetName = file.suggested_filename || file.filename;
        downloads.trackRemoteDownload(targetName, remoteWorkerId);
        const result = await downloadModel(
          file.download_url,
          cat,
          targetName,
          installDir,
          file.sha256 ?? undefined,
          remoteWorkerId,
        );
        if (result?.deduplicated) {
          skippedCount += 1;
        } else {
          downloadedCount += 1;
        }
        completedPaths.add(file.path);
      }

      if (completedPaths.size > 0) {
        const next = new Set(selectedPaths);
        for (const p of completedPaths) next.delete(p);
        selectedPaths = next;
      }

      await models.refresh(remoteWorkerId ?? undefined);
      batchStatus = locale.t("modelhub.hf.batch_done", {
        downloaded: String(downloadedCount),
        skipped: String(skippedCount),
      });
      if (repoTree) {
        await openRepo(repoTree.repo_id, repoTree.revision);
      }
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      batchError = msg;
      if (isAuthErrorMessage(msg)) {
        repoErrorGated = true;
      }
    } finally {
      downloadingBatch = false;
    }
  }

  async function inspectQuickLink(item: HfQuickLinkItem) {
    const repoId = extractHfRepoIdFromUrl(item.url);
    if (!repoId) {
      onUseQuickLink(item);
      return;
    }
    searchInput = item.url;
    await openRepo(item.url);
  }

  onMount(() => {
    void refreshTokenStatus();
    return () => {
      if (searchDebounceTimer) clearTimeout(searchDebounceTimer);
    };
  });
</script>

{#snippet fileRow(file: HfRepoFile, showFullPath: boolean)}
  {@const cat = fileCategory(file)}
  {@const targetName = file.suggested_filename || file.filename}
  {@const dl = downloads.active.get(targetName)}
  {@const isSelected = selectedPaths.has(file.path)}
  {@const isHighlighted = repoTree?.highlighted_file === file.path}
  <div
    class="rounded-lg border px-3 py-2 space-y-1.5 transition-colors {isHighlighted
      ? 'border-indigo-500/70 bg-indigo-500/10'
      : 'border-neutral-800 bg-neutral-950/70'}"
  >
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-2 min-w-0 flex-1">
        <input
          type="checkbox"
          checked={isSelected}
          disabled={!file.is_model_file || downloadingBatch}
          onchange={() => toggleFileSelection(file)}
          class="accent-indigo-500 shrink-0"
          aria-label={file.path}
        />
        <div class="min-w-0 flex-1">
          <div class="flex flex-wrap items-center gap-1.5 min-w-0">
            <span
              class="text-xs font-mono truncate {file.is_model_file ? 'text-neutral-100' : 'text-neutral-500'}"
              title={file.path}
            >
              {showFullPath ? file.path : file.filename}
            </span>
            {#if file.is_model_file && file.suggested_filename !== file.filename}
              <span
                class="text-[10px] text-neutral-500 font-mono truncate"
                title={file.suggested_filename}
              >
                → {file.suggested_filename}
              </span>
            {/if}
            {#if file.already_installed}
              <span
                class="px-1.5 py-0.5 rounded bg-emerald-500/15 border border-emerald-600/40 text-[10px] font-medium text-emerald-300 shrink-0"
                title={file.installed_path ?? ""}
              >
                {locale.t("modelhub.hf.installed_hash_match")}
              </span>
            {/if}
          </div>
        </div>
      </div>

      <div class="flex items-center gap-2 shrink-0">
        <span class="text-[11px] text-neutral-400 tabular-nums">{formatBytes(file.size)}</span>
        {#if file.is_model_file}
          <select
            value={cat}
            disabled={downloadingBatch}
            onchange={(e) => setFileCategory(file.path, e.currentTarget.value)}
            class="rounded border border-neutral-700 bg-neutral-900 px-2 py-1 text-[11px] text-neutral-200 focus:border-indigo-500 focus:outline-none"
            aria-label={locale.t("modelhub.direct.category")}
          >
            {#each HF_CATEGORIES as opt (opt.value)}
              <option value={opt.value}>{opt.label}</option>
            {/each}
          </select>
        {/if}
      </div>
    </div>

    {#if dl}
      {@const pct = dl.total > 0 ? Math.max(0, Math.min(100, Math.round((dl.downloaded / dl.total) * 100))) : 0}
      <div class="flex items-center gap-2 pl-6">
        <div class="flex-1 bg-neutral-800 rounded-full h-1.5 overflow-hidden">
          <div class="bg-indigo-400 h-full rounded-full transition-all" style="width: {pct}%"></div>
        </div>
        <span class="text-[10px] text-neutral-400 tabular-nums shrink-0">{pct}%</span>
        <button
          type="button"
          class="text-[10px] text-red-300 hover:text-red-200 underline cursor-pointer"
          onclick={() => void downloads.cancel(targetName)}
        >
          {locale.t("common.cancel")}
        </button>
      </div>
    {/if}
  </div>
{/snippet}

{#snippet treeNodeView(node: HfTreeNode, depth: number)}
  {#if node.kind === "folder"}
    {@const isExpanded = expandedFolders.has(node.path)}
    <div style="padding-left: {depth * 14}px;">
      <button
        type="button"
        class="w-full flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-neutral-300 hover:bg-neutral-800/70 transition-colors cursor-pointer"
        onclick={() => toggleFolderExpanded(node.path)}
      >
        <span class="flex items-center gap-1.5 min-w-0">
          <span class="text-[10px] text-neutral-500 font-mono w-3">{isExpanded ? "▾" : "▸"}</span>
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5 text-amber-400/80 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>
          <span class="font-mono truncate">{node.name}/</span>
        </span>
        <span class="text-[10px] text-neutral-500 shrink-0 tabular-nums">
          {node.fileCount} • {formatBytes(node.totalBytes)}
        </span>
      </button>
      {#if isExpanded}
        <div class="space-y-1.5 mt-1">
          {#each node.children as child (child.path)}
            {@render treeNodeView(child, depth + 1)}
          {/each}
        </div>
      {/if}
    </div>
  {:else}
    <div style="padding-left: {depth * 14}px;">
      {@render fileRow(node.file, false)}
    </div>
  {/if}
{/snippet}

<div class="space-y-4">
  <!-- Search & Token Toolbar -->
  <section class="rounded-xl border border-neutral-800 bg-neutral-900/60 p-4 space-y-3">
    <div class="flex flex-wrap items-end gap-3">
      <div class="flex-1 min-w-[240px]">
        <label for="hf-search-input" class="text-xs text-neutral-400 mb-1 flex items-center gap-1">
          {locale.t("modelhub.civitai.search")}
          <InfoTip text={locale.t("modelhub.hf.search_placeholder")} />
        </label>
        <input
          id="hf-search-input"
          name="hfSearch"
          type="text"
          bind:value={searchInput}
          oninput={handleSearchInputChange}
          onkeydown={(e) => {
            if (e.key === "Enter") handleSubmitInput();
          }}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500"
          placeholder={locale.t("modelhub.hf.search_placeholder")}
        />
      </div>

      <div class="w-40">
        <label for="hf-sort-select" class="text-xs text-neutral-400 mb-1 block">
          {locale.t("modelhub.civitai.sort_label")}
        </label>
        <select
          id="hf-sort-select"
          bind:value={sort}
          onchange={handleSortChange}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100"
        >
          {#each SORT_OPTIONS as opt (opt.value)}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </div>

      <div class="flex items-center gap-2">
        <button
          type="button"
          class="px-3 py-2 text-xs rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white transition-colors disabled:opacity-50"
          onclick={handleSubmitInput}
          disabled={searching || loadingRepo}
        >
          {parsedInput.kind === "repo"
            ? locale.t("modelhub.hf.inspect_btn")
            : locale.t("modelhub.hf.search_btn")}
        </button>
        {#if searchInput.trim() || hasSearched || repoTree}
          <button
            type="button"
            class="px-3 py-2 text-xs rounded-lg border border-neutral-700 text-neutral-300 hover:border-neutral-500 hover:text-neutral-100 transition-colors"
            onclick={resetToQuickLinks}
          >
            {locale.t("modelhub.hf.clear_selection")}
          </button>
        {/if}
        <button
          type="button"
          class="px-3 py-2 text-xs rounded-lg border transition-colors flex items-center gap-1.5 {tokenConfigured
            ? 'border-emerald-700/60 bg-emerald-500/10 text-emerald-300 hover:border-emerald-500'
            : 'border-neutral-700 text-neutral-300 hover:border-neutral-500'}"
          onclick={() => {
            tokenError = null;
            tokenModalOpen = true;
          }}
        >
          <span class="w-1.5 h-1.5 rounded-full {tokenConfigured ? 'bg-emerald-400' : 'bg-neutral-500'}"></span>
          {tokenConfigured ? locale.t("modelhub.hf.token_set_badge") : locale.t("modelhub.hf.token_btn")}
        </button>
      </div>
    </div>
  </section>

  <!-- Repo File Browser -->
  {#if loadingRepo}
    <div class="rounded-xl border border-neutral-800 bg-neutral-900/50 p-8 text-sm text-neutral-400 text-center">
      {locale.t("modelhub.hf.loading_repo")}
    </div>
  {:else if repoError}
    <div class="rounded-xl border border-red-800/70 bg-red-900/20 p-4 space-y-3 text-xs text-red-200">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <span>{repoError}</span>
        <div class="flex items-center gap-2">
          {#if repoErrorGated}
            <button
              type="button"
              class="px-2.5 py-1 rounded bg-amber-600 hover:bg-amber-500 text-white text-[11px] transition-colors"
              onclick={() => {
                tokenError = null;
                tokenModalOpen = true;
              }}
            >
              {locale.t("modelhub.hf.token_btn")}
            </button>
          {/if}
          <button
            type="button"
            class="px-2.5 py-1 rounded border border-neutral-700 text-neutral-200 hover:border-neutral-500 text-[11px]"
            onclick={backToResults}
          >
            {locale.t("modelhub.hf.back_to_results")}
          </button>
        </div>
      </div>
    </div>
  {:else if repoTree}
    <section class="rounded-xl border border-neutral-800 bg-neutral-900/60 p-4 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex flex-wrap items-center gap-2 min-w-0">
          <button
            type="button"
            class="px-2.5 py-1 text-xs rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500 hover:text-white transition-colors"
            onclick={backToResults}
          >
            ← {locale.t("modelhub.hf.back_to_results")}
          </button>
          <h3 class="text-sm font-semibold text-neutral-100 font-mono truncate">{repoTree.repo_id}</h3>
          {#if repoTree.gated}
            <span
              class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-amber-500/15 border border-amber-500/40 text-[10px] font-medium text-amber-300"
              title={locale.t("modelhub.hf.gated_tip")}
            >
              <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>
              {locale.t("modelhub.hf.gated_badge")}
            </span>
          {/if}
          {#if repoTree.pipeline_tag}
            <span class="px-2 py-0.5 rounded bg-neutral-800 text-[10px] text-neutral-300">{repoTree.pipeline_tag}</span>
          {/if}
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <div class="flex items-center gap-1 text-xs">
            <label for="hf-revision-input" class="text-neutral-400">{locale.t("modelhub.hf.revision")}</label>
            <input
              id="hf-revision-input"
              type="text"
              bind:value={revisionInput}
              onkeydown={(e) => {
                if (e.key === "Enter" && repoTree) {
                  void openRepo(repoTree.repo_id, revisionInput.trim() || "main");
                }
              }}
              class="w-28 bg-neutral-800 border border-neutral-700 rounded px-2 py-1 text-xs font-mono text-neutral-100"
            />
            <button
              type="button"
              class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500"
              onclick={() => repoTree && void openRepo(repoTree.repo_id, revisionInput.trim() || "main")}
            >
              {locale.t("modelhub.hf.load_revision")}
            </button>
          </div>
          <a
            href={`https://huggingface.co/${repoTree.repo_id}`}
            target="_blank"
            rel="noreferrer"
            class="px-2.5 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors"
          >
            {locale.t("modelhub.hf.open_repo")}
          </a>
        </div>
      </div>

      {#if repoTree.gated}
        <div class="rounded-lg border border-amber-700/60 bg-amber-950/30 px-3 py-2.5 space-y-2 text-xs text-amber-200">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span>{locale.t("modelhub.hf.gated_warning")}</span>
            <div class="flex items-center gap-2 shrink-0">
              <a
                href={`https://huggingface.co/${repoTree.repo_id}`}
                target="_blank"
                rel="noreferrer"
                class="px-2 py-1 rounded border border-amber-600/60 text-amber-200 hover:bg-amber-900/40 text-[11px]"
              >
                {locale.t("modelhub.hf.accept_on_hf")}
              </a>
              <button
                type="button"
                class="px-2 py-1 rounded bg-amber-600 hover:bg-amber-500 text-white text-[11px] transition-colors"
                onclick={() => {
                  inlineTokenOpen = !inlineTokenOpen;
                  tokenError = null;
                }}
              >
                {locale.t("modelhub.hf.token_btn")}
              </button>
            </div>
          </div>

          {#if inlineTokenOpen}
            <div class="flex flex-wrap items-center gap-2 pt-1 border-t border-amber-800/50">
              <input
                type={tokenEnvMode ? "text" : "password"}
                autocomplete="off"
                spellcheck="false"
                bind:value={tokenDraft}
                placeholder={tokenEnvMode ? locale.t("settings.key_env.placeholder") : locale.t("modelhub.hf.token_placeholder")}
                class="flex-1 min-w-[200px] bg-neutral-900 border border-neutral-700 rounded px-2.5 py-1.5 text-xs font-mono text-neutral-100"
              />
              <button
                type="button"
                disabled={tokenSaving || !tokenDraft.trim()}
                onclick={() => void saveToken(tokenDraft)}
                class="px-2.5 py-1.5 rounded bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white text-xs"
              >
                {locale.t("modelhub.hf.token_save")}
              </button>
              {#if tokenConfigured}
                <button
                  type="button"
                  disabled={tokenSaving}
                  onclick={() => void saveToken("")}
                  class="px-2.5 py-1.5 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
                >
                  {locale.t("modelhub.hf.token_clear")}
                </button>
              {/if}
              <KeyEnvToggle field="hf" bind:envMode={tokenEnvMode} />
              {#if tokenError}
                <span class="text-[11px] text-red-300 w-full">{tokenError}</span>
              {/if}
            </div>
          {/if}
        </div>
      {/if}

      <!-- View & Filter Controls -->
      <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
        <div class="flex flex-wrap items-center gap-2">
          <div class="inline-flex rounded-lg border border-neutral-700 overflow-hidden">
            <button
              type="button"
              class="px-2.5 py-1 text-xs transition-colors {viewMode === 'list' ? 'bg-indigo-600 text-white' : 'bg-neutral-800 text-neutral-300 hover:text-white'}"
              onclick={() => (viewMode = "list")}
            >
              {locale.t("modelhub.hf.view_list")}
            </button>
            <button
              type="button"
              class="px-2.5 py-1 text-xs transition-colors {viewMode === 'tree' ? 'bg-indigo-600 text-white' : 'bg-neutral-800 text-neutral-300 hover:text-white'}"
              onclick={() => (viewMode = "tree")}
            >
              {locale.t("modelhub.hf.view_tree")}
            </button>
          </div>

          <label class="flex items-center gap-1.5 text-xs text-neutral-300 cursor-pointer select-none">
            <input type="checkbox" bind:checked={modelFilesOnly} class="accent-indigo-500" />
            {locale.t("modelhub.hf.model_files_only")}
          </label>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          {#if viewMode === "tree"}
            <button
              type="button"
              class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500"
              onclick={expandAllFolders}
            >
              {locale.t("modelhub.hf.expand_all")}
            </button>
            <button
              type="button"
              class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500"
              onclick={collapseAllFolders}
            >
              {locale.t("modelhub.hf.collapse_all")}
            </button>
          {/if}
          <button
            type="button"
            class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500"
            onclick={selectAllMissing}
          >
            {locale.t("modelhub.hf.select_missing")}
          </button>
          {#if selectedPaths.size > 0}
            <button
              type="button"
              class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-400 hover:text-neutral-200"
              onclick={clearSelection}
            >
              {locale.t("modelhub.hf.clear_selection")}
            </button>
          {/if}
        </div>
      </div>

      {#if displayedFiles.length === 0}
        <div class="rounded-lg border border-neutral-800 bg-neutral-950/50 p-6 text-xs text-neutral-500 text-center">
          {locale.t("modelhub.hf.no_files")}
        </div>
      {:else if viewMode === "list"}
        <div class="space-y-1.5 max-h-[55vh] overflow-y-auto pr-1">
          {#each displayedFiles as file (file.path)}
            {@render fileRow(file, true)}
          {/each}
        </div>
      {:else}
        <div class="space-y-1.5 max-h-[55vh] overflow-y-auto pr-1">
          {#each folderTree as node (node.path)}
            {@render treeNodeView(node, 0)}
          {/each}
        </div>
      {/if}

      {#if batchError}
        <div class="rounded-lg border border-red-900/70 bg-red-900/20 px-3 py-2 text-xs text-red-300">
          {batchError}
        </div>
      {/if}
      {#if batchStatus}
        <div class="rounded-lg border border-emerald-800/60 bg-emerald-900/20 px-3 py-2 text-xs text-emerald-300">
          {batchStatus}
        </div>
      {/if}

      <!-- Footer Action Bar -->
      <div class="flex flex-wrap items-center justify-between gap-3 pt-2 border-t border-neutral-800">
        <span class="text-xs text-neutral-300 tabular-nums">
          {locale.t("modelhub.hf.selected_summary", {
            count: String(selectedDownloadableFiles.length),
            size: formatBytes(selectedBytes),
          })}
        </span>
        <button
          type="button"
          disabled={downloadingBatch || selectedDownloadableFiles.length === 0}
          onclick={() => void downloadSelected()}
          class="px-4 py-2 text-xs font-medium rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 disabled:cursor-not-allowed text-white transition-colors"
        >
          {downloadingBatch
            ? locale.t("modelhub.hf.downloading_selected")
            : locale.t("modelhub.hf.download_selected")}
        </button>
      </div>
    </section>

  <!-- Search Results -->
  {:else if searching}
    <div class="rounded-xl border border-neutral-800 bg-neutral-900/50 p-8 text-sm text-neutral-400 text-center">
      {locale.t("modelhub.hf.searching")}
    </div>
  {:else if searchError}
    <div class="rounded-lg border border-red-900/70 bg-red-900/20 px-3 py-2 text-xs text-red-300">
      {searchError}
    </div>
  {:else if hasSearched}
    {#if searchResults.length === 0}
      <div class="rounded-xl border border-neutral-800 bg-neutral-900/50 p-8 text-sm text-neutral-400 text-center">
        {locale.t("modelhub.hf.no_results")}
      </div>
    {:else}
      <div class="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3">
        {#each searchResults as model (model.id)}
          <button
            type="button"
            onclick={() => void openRepo(model.id)}
            class="rounded-xl border border-neutral-800 bg-neutral-900/60 hover:border-indigo-500/60 p-4 text-left space-y-2.5 transition-colors cursor-pointer"
          >
            <div class="flex items-start justify-between gap-2">
              <div class="min-w-0">
                <div class="text-sm font-medium text-neutral-100 truncate" title={model.id}>{model.id}</div>
                <div class="text-[11px] text-neutral-500 truncate">{model.author}</div>
              </div>
              {#if model.gated}
                <span
                  class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-amber-500/15 border border-amber-500/40 text-[10px] font-medium text-amber-300 shrink-0"
                  title={locale.t("modelhub.hf.gated_tip")}
                >
                  <svg xmlns="http://www.w3.org/2000/svg" class="w-2.5 h-2.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>
                  {locale.t("modelhub.hf.gated_badge")}
                </span>
              {/if}
            </div>

            <div class="flex flex-wrap items-center gap-3 text-[11px] text-neutral-400 tabular-nums">
              <span>↓ {formatCount(model.downloads)}</span>
              <span>♥ {formatCount(model.likes)}</span>
              {#if model.pipeline_tag}
                <span class="px-1.5 py-0.5 rounded bg-neutral-800 text-neutral-300 text-[10px]">
                  {model.pipeline_tag}
                </span>
              {/if}
            </div>

            {#if model.tags.length > 0}
              <div class="flex flex-wrap gap-1">
                {#each model.tags.slice(0, 4) as tag (tag)}
                  <span class="px-1.5 py-0.5 rounded bg-neutral-950 border border-neutral-800 text-[10px] text-neutral-400 truncate max-w-[140px]">
                    {tag}
                  </span>
                {/each}
                {#if model.tags.length > 4}
                  <span class="px-1.5 py-0.5 text-[10px] text-neutral-500">+{model.tags.length - 4}</span>
                {/if}
              </div>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
  {/if}

  <!-- Default Curated Quick Links when search/repo input is empty -->
  {#if showDefaultQuickLinks}
    <section class="rounded-xl border border-neutral-800 bg-neutral-900/60 p-4 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-sm font-semibold text-neutral-200">{locale.t("modelhub.hf.title")}</h3>
        <button
          type="button"
          class="px-3 py-1.5 text-xs rounded-lg border border-indigo-600/60 bg-indigo-500/10 text-indigo-300 hover:bg-indigo-500/20 transition-colors"
          onclick={() => void runSearch("")}
        >
          {locale.t("modelhub.hf.browse_popular")}
        </button>
      </div>
      <div class="grid grid-cols-1 md:grid-cols-3 gap-3">
        {#each quickLinks as item (item.url)}
          <div class="rounded-lg border border-neutral-800 bg-neutral-900 px-3 py-3 space-y-2">
            <p class="text-sm text-neutral-200">{item.label}</p>
            <p class="text-[11px] text-neutral-500 truncate" title={item.filename}>{item.filename}</p>
            <div class="flex flex-wrap items-center gap-2">
              <a
                href={item.url}
                target="_blank"
                rel="noreferrer"
                class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500 hover:text-neutral-100 transition-colors"
              >
                {locale.t("modelhub.hf.open")}
              </a>
              <button
                type="button"
                onclick={() => void inspectQuickLink(item)}
                class="px-2 py-1 text-[11px] rounded border border-indigo-700 text-indigo-300 hover:border-indigo-500 hover:text-indigo-200 transition-colors"
              >
                {locale.t("modelhub.hf.inspect_btn")}
              </button>
              <button
                type="button"
                onclick={() => onUseQuickLink(item)}
                class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500 hover:text-neutral-100 transition-colors"
              >
                {locale.t("modelhub.hf.use")}
              </button>
            </div>
          </div>
        {/each}
      </div>
    </section>
  {/if}
</div>

{#if tokenModalOpen && !dirPickerOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/70"
    onmousedown={(e) => {
      if (e.target === e.currentTarget) tokenModalOpen = false;
    }}
    onkeydown={(e) => {
      if (e.key === "Escape") tokenModalOpen = false;
    }}
  >
    <div class="bg-neutral-900 border border-neutral-700 rounded-xl p-5 w-[440px] max-w-[92vw] space-y-3 shadow-2xl">
      <div class="flex items-center justify-between">
        <h3 class="text-sm font-semibold text-neutral-100 flex items-center gap-1">
          {locale.t("modelhub.hf.token_title")}
          <InfoTip text={locale.t("settings.huggingface.token_tip")} />
        </h3>
        <button
          type="button"
          class="text-neutral-400 hover:text-white text-sm px-1"
          onclick={() => (tokenModalOpen = false)}
        >
          ✕
        </button>
      </div>

      <div>
        <input
          type={tokenEnvMode ? "text" : "password"}
          autocomplete="off"
          spellcheck="false"
          bind:value={tokenDraft}
          placeholder={tokenEnvMode
            ? locale.t("settings.key_env.placeholder")
            : tokenConfigured
              ? locale.t("settings.huggingface.token_set")
              : locale.t("modelhub.hf.token_placeholder")}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm font-mono text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500"
        />
        <KeyEnvToggle field="hf" bind:envMode={tokenEnvMode} />
      </div>

      {#if tokenError}
        <div class="text-xs text-red-400">{tokenError}</div>
      {:else if tokenSavedNotice}
        <div class="text-xs text-emerald-400">{locale.t("modelhub.hf.token_saved")}</div>
      {/if}

      <div class="flex items-center justify-between gap-2 pt-1">
        <a
          href="https://huggingface.co/settings/tokens"
          target="_blank"
          rel="noreferrer"
          class="text-[11px] text-indigo-400 hover:underline"
        >
          {locale.t("modelhub.hf.token_link")}
        </a>
        <div class="flex items-center gap-2">
          {#if tokenConfigured}
            <button
              type="button"
              disabled={tokenSaving}
              onclick={() => void saveToken("")}
              class="px-3 py-1.5 text-xs rounded-lg bg-neutral-800 hover:bg-neutral-700 text-neutral-300"
            >
              {locale.t("modelhub.hf.token_clear")}
            </button>
          {/if}
          <button
            type="button"
            disabled={tokenSaving || !tokenDraft.trim()}
            onclick={() => void saveToken(tokenDraft)}
            class="px-3 py-1.5 text-xs rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-40 text-white"
          >
            {locale.t("modelhub.hf.token_save")}
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}

{#if dirPickerOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/60"
    onkeydown={(e) => {
      if (e.key === "Escape") confirmDirPick(null);
    }}
  >
    <div class="bg-neutral-900 border border-neutral-700 rounded-xl p-5 w-105 max-w-[92vw] space-y-3">
      <h3 class="text-sm font-semibold text-neutral-100">
        {locale.t("modelhub.pick_dir.title")} ({dirPickerCategory})
      </h3>
      <div class="space-y-2">
        {#each dirPickerDirs as dir (dir.path)}
          <button
            type="button"
            class="w-full text-left px-3 py-2.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 border border-neutral-700 hover:border-indigo-500 transition-colors"
            onclick={() => confirmDirPick(dir.path)}
          >
            <div class="text-sm text-neutral-100 font-medium">{dir.label}</div>
            <div class="text-[11px] text-neutral-500 mt-0.5 break-all">{dir.path}</div>
          </button>
        {/each}
      </div>
      <button
        type="button"
        class="w-full px-3 py-2 text-sm text-neutral-400 hover:text-neutral-200 transition-colors"
        onclick={() => confirmDirPick(null)}
      >
        {locale.t("modelhub.pick_dir.cancel")}
      </button>
    </div>
  </div>
{/if}
