<script lang="ts">
  import { styles, type ArtistStyle } from "../../stores/styles.svelte.js";
  import { promptPresets, inlineChunkToken, type PromptPreset, type PresetMode } from "../../stores/promptPresets.svelte.js";
  import { saveTextFile } from "../../utils/api.js";
  import PresetActivationModal from "./PresetActivationModal.svelte";
  import { styleEditors } from "../../stores/styleEditors.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { progress } from "../../stores/progress.svelte.js";
  import { generateStyleThumbnail } from "../../utils/styleThumbnailGen.js";
  import { artistFavourites } from "../../artist-gallery/favourites.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { singleArtistSlug } from "../../utils/artistTag.js";
  import Spinner from "../ui/Spinner.svelte";

  interface Props {
    onclose?: () => void;
  }

  // eslint-disable-next-line @typescript-eslint/no-unused-vars
  let { onclose: _onclose }: Props = $props();

  let activeTab = $state<"styles" | "presets">("styles");

  // Styles tab state. The editor itself is mounted once at the app root and
  // opened through the styleEditors store, so it is not confined to this panel.
  let newName = $state("");

  // Presets tab state
  let activatingPresetId = $state<string | null>(null);
  let newPresetName = $state("");

  // Shared import/export
  let importStatus = $state<string | null>(null);
  let importError = $state<string | null>(null);
  let fileInput: HTMLInputElement | null = $state(null);

  // Older/imported styles may only have a tag, without a gallery slug.
  $effect(() => {
    if (activeTab === "styles" && connection.artistGalleryManifestUrl &&
        styles.styles.some((style) => style.artists.length === 1 && !style.artists[0].slug)) {
      void gallery.loadArtistIndex(connection.artistGalleryManifestUrl);
    }
  });

  function favouriteArtist(style: ArtistStyle) {
    const slug = singleArtistSlug(style.artists, gallery.artistTagIndex);
    if (!slug || artistFavourites.isFavourite(slug)) return;
    artistFavourites.add(slug);
    gallery.showToast(locale.t("style_creator.saved_artists", { count: 1 }), "success");
  }

  function createStyle() {
    const name = newName.trim() || locale.t("styles.manager.default_style_name", { n: String(styles.styles.length + 1) });
    const created = styles.create(name);
    newName = "";
    styleEditors.openStyle(created.id);
  }

  function confirmDelete(style: ArtistStyle) {
    if (!confirm(locale.t("styles.manager.delete_confirm", { name: style.name }))) return;
    styles.remove(style.id);
  }

  function createPreset() {
    const name = newPresetName.trim() || locale.t("styles.manager.default_preset_name", { n: String(promptPresets.presets.length + 1) });
    const created = promptPresets.create(name);
    newPresetName = "";
    styleEditors.openPreset(created.id);
  }

  function confirmDeletePreset(preset: PromptPreset) {
    if (!confirm(locale.t("styles.manager.delete_confirm", { name: preset.name }))) return;
    promptPresets.remove(preset.id);
  }

  function onPresetActivateClick(preset: PromptPreset) {
    if (promptPresets.isActive(preset.id)) {
      promptPresets.deactivate(preset.id);
      return;
    }
    activatingPresetId = preset.id;
  }

  function presetModeLabel(mode: PresetMode | null): string {
    if (mode === "prepend") return locale.t("generation.style_manager.mode_prepend");
    if (mode === "append") return locale.t("generation.style_manager.mode_append");
    if (mode === "wildcard") return locale.t("generation.style_manager.mode_wildcard");
    if (mode === "wildcard_ordered") return locale.t("generation.style_manager.mode_wildcard_ordered");
    return "";
  }

  function presetModeIcon(mode: PresetMode | null): string {
    if (mode === "prepend") return "↑";
    if (mode === "append") return "↓";
    if (mode === "wildcard") return "🎲";
    if (mode === "wildcard_ordered") return "1→";
    return "";
  }

  async function exportStyle(id: string) {
    importStatus = null;
    importError = null;
    const payload = styles.exportTxt(id);
    if (!payload) return;
    await saveTxt(payload.filename, payload.content);
  }

  async function exportPreset(id: string) {
    importStatus = null;
    importError = null;
    const payload = promptPresets.exportTxt(id);
    if (!payload) return;
    await saveTxt(payload.filename, payload.content);
  }

  async function saveTxt(filename: string, content: string) {
    const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
    try {
      if (isTauri) {
        const { save } = await import("@tauri-apps/plugin-dialog");
        const path = await save({
          defaultPath: filename,
          filters: [{ name: "Text", extensions: ["txt"] }],
        });
        if (!path) return;
        await saveTextFile(content, path);
        importStatus = locale.t("styles.manager.exported_to", { path });
      } else {
        const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = filename;
        document.body.appendChild(a);
        a.click();
        document.body.removeChild(a);
        URL.revokeObjectURL(url);
        importStatus = locale.t("styles.manager.downloaded", { filename });
      }
    } catch (e) {
      importError = e instanceof Error ? e.message : String(e);
    }
  }

  async function importTxt() {
    importStatus = null;
    importError = null;
    const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
    try {
      if (isTauri) {
        const { open } = await import("@tauri-apps/plugin-dialog");
        const { readTextFile } = await import("@tauri-apps/plugin-fs");
        const selected = await open({
          multiple: true,
          filters: [{ name: "Text", extensions: ["txt"] }],
        });
        if (!selected) return;
        const paths = Array.isArray(selected) ? selected : [selected];
        const files: Array<{ name: string; content: string }> = [];
        for (const path of paths) {
          if (typeof path !== "string") continue;
          const content = await readTextFile(path);
          const name = path.split(/[\\/]/).pop() ?? path;
          files.push({ name, content });
        }
        applyFiles(files);
      } else {
        fileInput?.click();
      }
    } catch (e) {
      importError = e instanceof Error ? e.message : String(e);
    }
  }

  async function onFilePicked(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const picked = Array.from(input.files ?? []);
    input.value = "";
    if (picked.length === 0) return;
    try {
      const files: Array<{ name: string; content: string }> = [];
      for (const f of picked) {
        files.push({ name: f.name, content: await f.text() });
      }
      applyFiles(files);
    } catch (err) {
      importError = err instanceof Error ? err.message : String(err);
    }
  }

  function applyFiles(files: Array<{ name: string; content: string }>) {
    if (files.length === 0) return;
    const isStylesTab = activeTab === "styles";
    let imported = 0;
    let renamed = 0;
    for (const f of files) {
      try {
        if (isStylesTab) {
          const { renamed: r } = styles.importTxt(f.name, f.content);
          if (r) renamed++;
        } else {
          const { renamed: r } = promptPresets.importTxt(f.name, f.content);
          if (r) renamed++;
        }
        imported++;
      } catch (e) {
        importError = e instanceof Error ? e.message : String(e);
      }
    }
    const kind = isStylesTab ? "style" : "preset";
    importStatus =
      imported > 0
        ? locale.t("styles.manager.imported", {
            count: String(imported),
            renamed: renamed > 0 ? locale.t("styles.manager.imported_renamed", { count: String(renamed) }) : "",
          })
        : null;
  }
</script>

<div class="flex flex-col h-full overflow-y-auto px-3 py-2">
    <div class="mb-3 flex items-start justify-between gap-3">
      <div>
        <h2 class="text-sm font-semibold text-neutral-100">
          {activeTab === "styles" ? locale.t("bottom_panel.tab.styles") : locale.t("styles.manager.title_presets")}
        </h2>
        <p class="text-[11px] text-neutral-500">
          {activeTab === "styles" ? locale.t("styles.manager.desc_styles") : locale.t("styles.manager.desc_presets")}
        </p>
      </div>
    </div>

    <!-- Tabs -->
    <div class="mb-4 flex gap-1 border-b border-neutral-800">
      <button
        type="button"
        class="px-3 py-1.5 text-xs transition-colors border-b-2 {activeTab === 'styles' ? 'border-indigo-500 text-neutral-100' : 'border-transparent text-neutral-500 hover:text-neutral-300'}"
        onclick={() => (activeTab = "styles")}
      >
        {locale.t("styles.manager.tab_styles")} <span class="text-[10px] text-neutral-500">({styles.styles.length})</span>
      </button>
      <button
        type="button"
        class="px-3 py-1.5 text-xs transition-colors border-b-2 {activeTab === 'presets' ? 'border-indigo-500 text-neutral-100' : 'border-transparent text-neutral-500 hover:text-neutral-300'}"
        onclick={() => (activeTab = "presets")}
      >
        {locale.t("styles.manager.tab_presets")} <span class="text-[10px] text-neutral-500">({promptPresets.presets.length})</span>
      </button>
    </div>

{#if activeTab === "styles"}
    <!-- Create -->
    <section class="mb-5 flex items-end gap-2 rounded-lg border border-neutral-800 bg-neutral-950/50 p-2">
      <div class="flex-1">
        <label for="sty-mgr-new-name" class="mb-1 block text-[10px] uppercase tracking-wide text-neutral-500">{locale.t("styles.manager.new_style")}</label>
        <input
          id="sty-mgr-new-name"
          type="text"
          bind:value={newName}
          onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); createStyle(); } }}
          placeholder={locale.t("styles.manager.name_optional")}
          class="w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-sm text-neutral-100 placeholder-neutral-500 focus:border-indigo-500 focus:outline-none"
        />
      </div>
      <button
        type="button"
        class="rounded bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500"
        onclick={createStyle}
      >{locale.t("styles.manager.create_btn")}</button>
    </section>

    <!-- List -->
    <section class="mb-5">
      {#if styles.styles.length === 0}
        <p class="rounded border border-dashed border-neutral-800 bg-neutral-950/50 p-4 text-center text-[11px] text-neutral-500">
          {locale.t("styles.manager.empty_styles")}
        </p>
      {:else}
        <ul class="space-y-2">
          {#each styles.styles as style (style.id)}
            {@const active = styles.isActive(style.id)}
            <li>
              <div
                role="button"
                tabindex="0"
                class="flex cursor-pointer items-center gap-3 rounded-lg border {active ? 'border-indigo-500/60 bg-indigo-500/5' : 'border-neutral-800 bg-neutral-950/60 hover:border-neutral-700'} p-2 transition-colors"
                onclick={() => styles.toggleActive(style.id)}
                onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); styles.toggleActive(style.id); } }}
              >
              <div class="h-14 w-14 shrink-0 overflow-hidden rounded border border-neutral-800 bg-neutral-900">
                {#if style.thumbnail}
                  <!-- The full-size view is a lightbox mounted at the app root,
                       so it covers the window rather than this panel. -->
                  <button
                    type="button"
                    class="h-full w-full cursor-zoom-in"
                    title={locale.t("styles.manager.view_thumb")}
                    aria-label={locale.t("styles.manager.view_thumb")}
                    onclick={(e) => { e.stopPropagation(); styleEditors.openThumbnail(style.id); }}
                  >
                    <img src={style.thumbnail} alt="" class="h-full w-full object-cover" />
                  </button>
                {:else}
                  <!-- No thumbnail: offer to render one from the prompt the
                       user has typed right now, with this style's tags on top. -->
                  <button
                    type="button"
                    class="flex h-full w-full items-center justify-center px-1 text-center text-[9px] leading-tight text-neutral-500 hover:text-indigo-300 disabled:cursor-default disabled:text-neutral-600 disabled:hover:text-neutral-600"
                    title={locale.t("styles.manager.gen_thumb")}
                    aria-label={locale.t("styles.manager.gen_thumb")}
                    disabled={style.artists.length === 0 || progress.isGenerating}
                    onclick={(e) => { e.stopPropagation(); void generateStyleThumbnail(style.id); }}
                  >
                    {#if styles.pendingThumbnail?.styleId === style.id}
                      <Spinner class="text-indigo-500" />
                    {:else}
                      {locale.t("styles.manager.no_thumb")}
                    {/if}
                  </button>
                {/if}
              </div>
              <div class="flex-1 min-w-0">
                <div class="flex items-center gap-2">
                  <p class="truncate text-sm text-neutral-100">{style.name}</p>
                  {#if style.negative.trim()}
                    <span class="shrink-0 rounded-full border border-red-500/50 bg-red-500/10 px-1.5 py-px text-[9px] leading-none text-red-300" title={locale.t("prompt_uc.pill_title", { tags: style.negative.trim() })}>{locale.t("prompt_uc.label")}</span>
                  {/if}
                  {#if active}
                    <span class="shrink-0 rounded-full border border-indigo-500/40 bg-indigo-500/10 px-1.5 py-0.5 text-[9px] uppercase tracking-wide text-indigo-300">{locale.t("styles.manager.active")}</span>
                  {/if}
                </div>
                <p class="truncate text-[11px] text-neutral-500">
                  {style.artists.length === 1 ? locale.t("styles.manager.artists_count", { count: String(style.artists.length) }) : locale.t("styles.manager.artists_count_plural", { count: String(style.artists.length) })} · {locale.t("styles.manager.overall_weight", { weight: locale.formatDecimal(style.overallWeight, 2) })}
                </p>
                {#if style.artists.length === 1}
                  {@const slug = singleArtistSlug(style.artists, gallery.artistTagIndex)}
                  {@const favourited = !!slug && artistFavourites.isFavourite(slug)}
                  <button
                    type="button"
                    class="touch-target mt-1 rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-300 hover:text-indigo-200 disabled:opacity-50"
                    disabled={!slug || favourited}
                    title={locale.t(!slug ? "styles.manager.artist_unresolved" : "styles.manager.favourite_artist_hint")}
                    onclick={(e) => { e.stopPropagation(); favouriteArtist(style); }}
                  >{locale.t(favourited ? "styles.manager.artist_favourited" : "styles.manager.favourite_artist")}</button>
                {/if}
              </div>
              <div class="flex shrink-0 items-center gap-1" onclick={(e) => e.stopPropagation()} role="presentation">
                <button
                  type="button"
                  class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] {active ? 'text-indigo-300 hover:text-neutral-200' : 'text-neutral-300 hover:text-indigo-200'}"
                  onclick={() => styles.toggleActive(style.id)}
                  title={active ? locale.t("styles.manager.deactivate") : locale.t("styles.manager.activate")}
                >{active ? locale.t("styles.manager.deactivate") : locale.t("styles.manager.activate")}</button>
                <button
                  type="button"
                  class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-300 hover:text-indigo-200"
                  onclick={() => styleEditors.openStyle(style.id)}
                >{locale.t("common.edit")}</button>
                <button
                  type="button"
                  class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-400 hover:text-neutral-200"
                  onclick={() => styles.duplicate(style.id)}
                  title={locale.t("common.duplicate")}
                >⧉</button>
                <button
                  type="button"
                  class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-400 hover:text-indigo-200"
                  onclick={() => exportStyle(style.id)}
                  title={locale.t("styles.manager.export_txt")}
                  aria-label={locale.t("styles.manager.export_aria", { name: style.name })}
                >↓</button>
                <button
                  type="button"
                  class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-400 hover:bg-red-500/10 hover:text-red-300"
                  onclick={() => confirmDelete(style)}
                  title={locale.t("common.delete")}
                  aria-label={locale.t("styles.manager.delete_aria", { name: style.name })}
                >✕</button>
              </div>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
{:else}
    <!-- Presets: create -->
    <section class="mb-5 flex items-end gap-2 rounded-lg border border-neutral-800 bg-neutral-950/50 p-2">
      <div class="flex-1">
        <label for="pst-mgr-new-name" class="mb-1 block text-[10px] uppercase tracking-wide text-neutral-500">{locale.t("styles.manager.new_preset")}</label>
        <input
          id="pst-mgr-new-name"
          type="text"
          bind:value={newPresetName}
          onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); createPreset(); } }}
          placeholder={locale.t("styles.manager.name_optional")}
          class="w-full rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-sm text-neutral-100 placeholder-neutral-500 focus:border-indigo-500 focus:outline-none"
        />
      </div>
      <button
        type="button"
        class="rounded bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500"
        onclick={createPreset}
      >{locale.t("styles.manager.create_btn")}</button>
    </section>

    <!-- Presets: list -->
    <section class="mb-5">
      {#if promptPresets.presets.length === 0}
        <p class="rounded border border-dashed border-neutral-800 bg-neutral-950/50 p-4 text-center text-[11px] text-neutral-500">
          {locale.t("styles.manager.empty_presets")}
        </p>
      {:else}
        <ul class="space-y-2">
          {#each promptPresets.presets as preset (preset.id)}
            {@const active = promptPresets.isActive(preset.id)}
            {@const mode = promptPresets.activeMode(preset.id)}
            {@const choiceCount = promptPresets.countChoices(preset.id)}
            <li>
              <div
                role="button"
                tabindex="0"
                class="cursor-pointer rounded-lg border {active ? 'border-indigo-500/60 bg-indigo-500/5' : 'border-neutral-800 bg-neutral-950/60 hover:border-neutral-700'} p-2 transition-colors"
                onclick={() => onPresetActivateClick(preset)}
                onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onPresetActivateClick(preset); } }}
              >
              <div class="flex items-center gap-3">
                <div class="flex-1 min-w-0">
                  <div class="flex items-center gap-2">
                    <p class="truncate text-sm text-neutral-100">{preset.name}</p>
                    {#if preset.negative.trim()}
                      <span class="shrink-0 rounded-full border border-red-500/50 bg-red-500/10 px-1.5 py-px text-[9px] leading-none text-red-300" title={locale.t("prompt_uc.pill_title", { tags: preset.negative.trim() })}>{locale.t("prompt_uc.label")}</span>
                    {/if}
                    {#if active && mode}
                      <span class="shrink-0 rounded-full border border-indigo-500/40 bg-indigo-500/10 px-1.5 py-0.5 text-[9px] uppercase tracking-wide text-indigo-300">
                        {presetModeIcon(mode)} {presetModeLabel(mode)}
                      </span>
                    {/if}
                  </div>
                  {#if preset.content || !preset.negative.trim()}
                    <p class="mt-0.5 truncate font-mono text-[11px] text-neutral-500">
                      {preset.content || locale.t("common.empty")}
                    </p>
                  {/if}
                  {#if preset.negative.trim()}
                    <p class="truncate font-mono text-[11px] text-red-300/70">{preset.negative.trim()}</p>
                  {/if}
                  <p class="flex items-center gap-2 text-[10px] text-neutral-600">
                    <span>{choiceCount === 1 ? locale.t("styles.manager.wildcard_options", { count: String(choiceCount) }) : locale.t("styles.manager.wildcard_options_plural", { count: String(choiceCount) })}</span>
                    <button
                      type="button"
                      class="rounded border border-neutral-800 bg-neutral-900 px-1.5 py-0.5 font-mono text-[10px] text-neutral-400 hover:border-indigo-500/40 hover:text-indigo-200"
                      title={locale.t("styles.manager.inline_token_title")}
                      onclick={(e) => { e.stopPropagation(); void navigator.clipboard?.writeText(inlineChunkToken(preset.name)); }}
                    >{inlineChunkToken(preset.name)}</button>
                  </p>
                </div>
                <div class="flex shrink-0 items-center gap-1" onclick={(e) => e.stopPropagation()} role="presentation">
                  <button
                    type="button"
                    class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] {active ? 'text-indigo-300 hover:text-neutral-200' : 'text-neutral-300 hover:text-indigo-200'}"
                    onclick={() => onPresetActivateClick(preset)}
                    title={active ? locale.t("styles.manager.deactivate") : locale.t("styles.manager.activate_ellipsis")}
                  >{active ? locale.t("styles.manager.deactivate") : locale.t("styles.manager.activate_ellipsis")}</button>
                  {#if active && mode}
                    <button
                      type="button"
                      class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-400 hover:text-indigo-200"
                      onclick={() => (activatingPresetId = preset.id)}
                      title={locale.t("styles.manager.change_mode")}
                    >{locale.t("styles.manager.mode_btn")}</button>
                  {/if}
                  <button
                    type="button"
                    class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-300 hover:text-indigo-200"
                    onclick={() => styleEditors.openPreset(preset.id)}
                  >{locale.t("common.edit")}</button>
                  <button
                    type="button"
                    class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-400 hover:text-neutral-200"
                    onclick={() => promptPresets.duplicate(preset.id)}
                    title={locale.t("common.duplicate")}
                  >⧉</button>
                  <button
                    type="button"
                    class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-400 hover:text-indigo-200"
                    onclick={() => exportPreset(preset.id)}
                    title={locale.t("styles.manager.export_txt")}
                    aria-label={locale.t("styles.manager.export_aria", { name: preset.name })}
                  >↓</button>
                  <button
                    type="button"
                    class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-[11px] text-neutral-400 hover:bg-red-500/10 hover:text-red-300"
                    onclick={() => confirmDeletePreset(preset)}
                    title={locale.t("common.delete")}
                    aria-label={locale.t("styles.manager.delete_aria", { name: preset.name })}
                  >✕</button>
                </div>
              </div>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </section>
{/if}

    <!-- Import / export -->
    <section class="rounded-lg border border-neutral-800 bg-neutral-950/50 p-3 space-y-2">
      <h3 class="text-[10px] uppercase tracking-wide text-neutral-500">
        {locale.t("styles.manager.import_export", { kind: activeTab === "styles" ? "styles" : "chunks" })}
      </h3>
      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          class="rounded border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:border-indigo-500"
          onclick={importTxt}
        >{locale.t("styles.manager.import_txt")}</button>
        <input
          bind:this={fileInput}
          type="file"
          accept=".txt,text/plain"
          multiple
          class="hidden"
          onchange={onFilePicked}
        />
      </div>
      <p class="text-[10px] text-neutral-500">
        {activeTab === "styles" ? locale.t("styles.manager.help_styles") : locale.t("styles.manager.help_presets")}
        {locale.t("styles.manager.help_export", { kind: activeTab === "styles" ? "style" : "chunk" })}
      </p>
      {#if importStatus}
        <p class="text-[11px] text-emerald-400">{importStatus}</p>
      {/if}
      {#if importError}
        <p class="text-[11px] text-red-400">{importError}</p>
      {/if}
    </section>
</div>

{#if activatingPresetId}
  <PresetActivationModal
    presetId={activatingPresetId}
    onclose={() => (activatingPresetId = null)}
  />
{/if}
