<script lang="ts">
  import { onMount } from "svelte";
  import { tagger } from "../../stores/tagger.svelte.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { isTauri } from "../../utils/ipc.js";
  import { CHECKERBOARD_CLASS } from "../../utils/transparentBackdrop.js";
  import TaggerModelPicker from "./TaggerModelPicker.svelte";
  import TaggerControls from "./TaggerControls.svelte";
  import TaggerResults from "./TaggerResults.svelte";
  import TaggerGalleryPickerModal from "./TaggerGalleryPickerModal.svelte";

  interface Props {
    onSendToGenerate: () => void;
    onOpenSettings?: () => void;
  }

  let { onSendToGenerate, onOpenSettings }: Props = $props();

  let fileInput = $state<HTMLInputElement | undefined>();
  let isDragOver = $state(false);
  let showGalleryPicker = $state(false);
  let exportingZip = $state(false);

  onMount(() => {
    void tagger.ensureInitialized();
  });

  const selectedItem = $derived(tagger.selectedItem);
  const doneCount = $derived(tagger.items.filter((i) => i.status === "done" && i.result).length);
  const pendingCount = $derived(tagger.items.filter((i) => i.status !== "done").length);

  const dlPercent = $derived(
    tagger.downloadProgress && tagger.downloadProgress.total > 0
      ? Math.round((tagger.downloadProgress.downloaded / tagger.downloadProgress.total) * 100)
      : 0,
  );

  async function handleBrowse() {
    if (isTauri) {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({
        multiple: true,
        filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "gif", "bmp"] }],
      });
      if (!picked) return;
      const paths = Array.isArray(picked) ? picked : [picked];
      await tagger.addFilePaths(paths);
    } else {
      fileInput?.click();
    }
  }

  async function handleFileChange(e: Event) {
    const input = e.target as HTMLInputElement;
    if (input.files && input.files.length > 0) {
      await tagger.addFiles(Array.from(input.files));
    }
    input.value = "";
  }

  async function handleDrop(e: DragEvent) {
    e.preventDefault();
    e.stopPropagation();
    isDragOver = false;
    if (e.dataTransfer?.files && e.dataTransfer.files.length > 0) {
      await tagger.addFiles(Array.from(e.dataTransfer.files));
    }
  }

  async function handlePasteClick() {
    const ok = await tagger.addClipboardImage();
    if (!ok) {
      gallery.showToast(locale.t("common.no_clipboard_image"), "info");
    }
  }

  async function handleWindowPaste(e: ClipboardEvent) {
    const target = e.target as HTMLElement | null;
    if (
      target &&
      (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)
    ) {
      return;
    }
    const items = Array.from(e.clipboardData?.items ?? []);
    const files = items
      .filter((it) => it.type.startsWith("image/"))
      .map((it) => it.getAsFile())
      .filter((f): f is File => f !== null);
    if (files.length > 0) {
      e.preventDefault();
      await tagger.addFiles(files);
    } else {
      const ok = await tagger.addClipboardImage();
      if (ok) e.preventDefault();
    }
  }

  function handleSendToPrompt(text: string, target: "positive" | "negative", append: boolean) {
    if (!text) return;
    if (target === "positive") {
      if (append && generation.positivePrompt.trim()) {
        generation.positivePrompt = `${generation.positivePrompt.trim()}, ${text}`;
      } else {
        generation.positivePrompt = text;
      }
      generation.saveSettings();
      if (!append) onSendToGenerate();
      else gallery.showToast(locale.t("tagger.appended_positive"), "success");
    } else {
      generation.negativePrompt = text;
      generation.saveSettings();
      onSendToGenerate();
    }
  }

  async function handleExportZip() {
    if (exportingZip || doneCount === 0) return;
    exportingZip = true;
    try {
      await tagger.exportBatchZip();
    } catch (e) {
      gallery.showToast(e instanceof Error ? e.message : String(e), "error");
    } finally {
      exportingZip = false;
    }
  }
</script>

<svelte:window onpaste={handleWindowPaste} />

<div class="flex h-full min-h-0 flex-col lg:flex-row overflow-hidden">
  <!-- Left sidebar: model picker + thresholds + formatting -->
  <aside class="w-full lg:w-[22.5rem] shrink-0 overflow-y-auto border-b lg:border-b-0 lg:border-r border-neutral-800 bg-neutral-900/40 p-4 space-y-4">
    <div class="flex items-center justify-between gap-2">
      <h1 class="text-base font-semibold text-neutral-100">{locale.t("tagger.title")}</h1>
      <button
        type="button"
        onclick={() => void tagger.unloadModels()}
        disabled={tagger.busy}
        title={locale.t("tagger.unload_tip")}
        class="rounded-lg border border-neutral-700 bg-neutral-900 px-2.5 py-1 text-[11px] text-neutral-300 hover:bg-neutral-800 disabled:opacity-40 cursor-pointer"
      >{locale.t("tagger.unload")}</button>
    </div>

    <TaggerModelPicker {onOpenSettings} />
    <TaggerControls />
  </aside>

  <!-- Right workspace -->
  <section class="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden">
    <!-- Action bar -->
    <div class="shrink-0 flex flex-wrap items-center justify-between gap-2 border-b border-neutral-800 bg-neutral-900/30 px-4 py-2.5">
      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => void handleBrowse()}
          class="rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:bg-neutral-700 cursor-pointer"
        >{locale.t("tagger.add_images")}</button>
        <button
          type="button"
          onclick={() => void handlePasteClick()}
          class="rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:bg-neutral-700 cursor-pointer"
        >{locale.t("generation.interrogate.paste_clipboard")}</button>
        <button
          type="button"
          onclick={() => { showGalleryPicker = true; }}
          class="rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:bg-neutral-700 cursor-pointer"
        >{locale.t("tagger.pick_from_gallery")}</button>
        {#if tagger.items.length > 0}
          <button
            type="button"
            onclick={() => tagger.clearItems()}
            disabled={tagger.busy}
            class="rounded-lg px-2.5 py-1.5 text-xs text-neutral-400 hover:bg-neutral-800 hover:text-red-300 disabled:opacity-40 cursor-pointer"
          >{locale.t("tagger.clear_all")}</button>
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-2">
        {#if doneCount > 0}
          <button
            type="button"
            onclick={() => void handleExportZip()}
            disabled={exportingZip || tagger.busy}
            class="rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:bg-neutral-700 disabled:opacity-40 cursor-pointer"
          >{exportingZip ? "..." : locale.t("tagger.export_zip")}</button>
        {/if}

        {#if tagger.busy && tagger.items.length > 1}
          <button
            type="button"
            onclick={() => tagger.cancelBatch()}
            class="rounded-lg bg-red-700 px-3 py-1.5 text-xs font-medium text-white hover:bg-red-600 cursor-pointer"
          >{locale.t("common.cancel")}</button>
        {:else}
          {#if tagger.items.length > 1 && pendingCount > 0}
            <button
              type="button"
              onclick={() => void tagger.runBatch(false)}
              disabled={tagger.busy}
              class="rounded-lg bg-indigo-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40 cursor-pointer"
            >{locale.t("tagger.tag_all", { count: String(tagger.items.length) })}</button>
          {/if}
          {#if selectedItem}
            <button
              type="button"
              onclick={() => void tagger.runSelected()}
              disabled={tagger.busy}
              class="rounded-lg bg-indigo-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40 cursor-pointer"
            >{tagger.busy ? locale.t("tagger.tagging") : locale.t("tagger.tag_image")}</button>
          {/if}
        {/if}
      </div>
    </div>

    <!-- Stage / download / error banners -->
    {#if tagger.downloadProgress}
      <div class="shrink-0 border-b border-neutral-800 bg-indigo-950/30 px-4 py-2 space-y-1">
        <div class="flex justify-between text-xs text-indigo-200">
          <span>{tagger.downloadProgress.filename}</span>
          <span>{dlPercent}%</span>
        </div>
        <div class="h-1.5 rounded-full bg-neutral-800 overflow-hidden">
          <div class="h-full bg-indigo-500 transition-all" style="width: {dlPercent}%"></div>
        </div>
      </div>
    {:else if tagger.busy}
      <div class="shrink-0 border-b border-neutral-800 bg-neutral-900/70 px-4 py-2 flex items-center gap-3 text-xs text-neutral-300">
        <span class="h-3 w-3 rounded-full bg-indigo-400 animate-pulse"></span>
        <span>
          {#if tagger.stage === "loading_model"}
            {locale.t("generation.interrogate.loading_model")}
          {:else}
            {locale.t("generation.interrogate.running_inference")}
          {/if}
        </span>
        {#if tagger.batchProgress && tagger.batchProgress.total > 1}
          <span class="ml-auto font-mono text-neutral-400">
            {tagger.batchProgress.done}/{tagger.batchProgress.total}
          </span>
        {/if}
      </div>
    {/if}

    {#if tagger.error}
      <div class="shrink-0 border-b border-red-900/50 bg-red-950/30 px-4 py-2 flex items-center justify-between gap-2 text-xs text-red-300">
        <span class="break-all">{tagger.error}</span>
        <button
          type="button"
          onclick={() => { tagger.error = null; }}
          class="text-red-400 hover:text-red-200 cursor-pointer"
        >×</button>
      </div>
    {/if}

    <!-- Body -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="flex-1 min-h-0 overflow-y-auto p-4 space-y-4 {isDragOver ? 'bg-indigo-500/5' : ''}"
      ondragenter={(e) => { e.preventDefault(); isDragOver = true; }}
      ondragover={(e) => { e.preventDefault(); isDragOver = true; }}
      ondragleave={() => { isDragOver = false; }}
      ondrop={handleDrop}
    >
      {#if !selectedItem}
        <div
          class="flex h-full min-h-[320px] flex-col items-center justify-center gap-4 rounded-3xl border-2 border-dashed transition-colors {isDragOver
            ? 'border-indigo-500 bg-indigo-500/10'
            : 'border-neutral-800 bg-neutral-900/30'}"
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-10 w-10 text-neutral-500" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20.59 13.41l-7.17 7.17a2 2 0 0 1-2.83 0L2 12V2h10l8.59 8.59a2 2 0 0 1 0 2.82z"/><line x1="7" y1="7" x2="7.01" y2="7"/></svg>
          <span class="text-sm text-neutral-300">{locale.t("tagger.dropzone_label")}</span>
          <div class="flex flex-wrap items-center justify-center gap-2">
            <button
              type="button"
              onclick={() => void handleBrowse()}
              class="rounded-xl bg-indigo-600 px-4 py-2 text-xs font-medium text-white hover:bg-indigo-500 cursor-pointer"
            >{locale.t("tagger.add_images")}</button>
            <button
              type="button"
              onclick={() => void handlePasteClick()}
              class="rounded-xl border border-neutral-700 bg-neutral-800 px-4 py-2 text-xs text-neutral-200 hover:bg-neutral-700 cursor-pointer"
            >{locale.t("generation.interrogate.paste_clipboard")}</button>
            <button
              type="button"
              onclick={() => { showGalleryPicker = true; }}
              class="rounded-xl border border-neutral-700 bg-neutral-800 px-4 py-2 text-xs text-neutral-200 hover:bg-neutral-700 cursor-pointer"
            >{locale.t("tagger.pick_from_gallery")}</button>
          </div>
        </div>
      {:else}
        {#if tagger.items.length > 1}
          <div class="flex items-center gap-2 overflow-x-auto pb-1">
            {#each tagger.items as item (item.id)}
              {@const active = item.id === selectedItem.id}
              <div class="relative shrink-0">
                <button
                  type="button"
                  onclick={() => { tagger.selectedId = item.id; }}
                  class="relative h-16 w-16 overflow-hidden rounded-xl border-2 cursor-pointer transition-all {active
                    ? 'border-indigo-500 ring-2 ring-indigo-500/30'
                    : 'border-neutral-800 hover:border-neutral-600'}"
                >
                  {#if item.previewUrl}
                    <img src={item.previewUrl} alt={item.name} class="h-full w-full object-cover" />
                  {/if}
                  <span
                    class="absolute bottom-1 left-1 h-2.5 w-2.5 rounded-full border border-black/50 {item.status === 'done'
                      ? 'bg-emerald-400'
                      : item.status === 'running'
                        ? 'bg-amber-400 animate-pulse'
                        : item.status === 'error'
                          ? 'bg-red-500'
                          : 'bg-neutral-500'}"
                  ></span>
                </button>
                <button
                  type="button"
                  onclick={() => tagger.removeItem(item.id)}
                  aria-label={locale.t("common.close")}
                  class="absolute -top-1.5 -right-1.5 flex h-4 w-4 items-center justify-center rounded-full bg-neutral-800 text-[10px] text-neutral-300 hover:bg-red-600 hover:text-white cursor-pointer"
                >×</button>
              </div>
            {/each}
          </div>
        {/if}

        <div class="grid grid-cols-1 xl:grid-cols-12 gap-4 items-start">
          <div class="xl:col-span-5 rounded-2xl border border-neutral-800 bg-neutral-900/70 p-2 flex items-center justify-center">
            {#if selectedItem.previewUrl}
              <img
                src={selectedItem.previewUrl}
                alt={selectedItem.name}
                class="max-h-[420px] w-auto rounded-xl object-contain {CHECKERBOARD_CLASS}"
              />
            {:else}
              <span class="py-12 text-xs text-neutral-500">{selectedItem.name}</span>
            {/if}
          </div>
          <div class="xl:col-span-7 min-w-0">
            <TaggerResults
              item={selectedItem}
              onSendToPrompt={handleSendToPrompt}
              onDescribeApplied={() => {
                generation.saveSettings();
                gallery.showToast(locale.t("tagger.applied_describe"), "success");
              }}
            />
          </div>
        </div>
      {/if}
    </div>
  </section>

  <input
    bind:this={fileInput}
    type="file"
    accept="image/png,image/jpeg,image/webp,image/gif,image/bmp"
    multiple
    onchange={handleFileChange}
    class="hidden"
  />
</div>

{#if showGalleryPicker}
  <TaggerGalleryPickerModal
    onAdd={(imgs) => void tagger.addGalleryImages(imgs)}
    onclose={() => { showGalleryPicker = false; }}
  />
{/if}
