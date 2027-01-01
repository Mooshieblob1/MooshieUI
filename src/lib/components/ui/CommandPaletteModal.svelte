<script lang="ts">
  import { untrack } from "svelte";
  import { portal } from "../../utils/portal.js";
  import {
    buildPaletteItems,
    filterPaletteItems,
    groupPaletteItems,
    type CommandPaletteGroup,
    type CommandPaletteItem,
  } from "../../utils/commandPalette.js";
  import { shortcuts } from "../../stores/shortcuts.svelte.js";
  import { formatCombo, splitComboParts } from "../../utils/shortcuts.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { generationTabs } from "../../stores/generationTabs.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import { NOVELAI_MODELS } from "../../utils/novelaiModels.js";
  import { COMFY_PARTNER_IMAGE_MODELS } from "../../utils/comfyImageModels.js";
  import { savedCharacters } from "../../stores/savedCharacters.svelte.js";
  import { styles as stylesStore } from "../../stores/styles.svelte.js";
  import { promptPresets } from "../../stores/promptPresets.svelte.js";
  import { profiles } from "../../stores/profiles.svelte.js";
  import { progress } from "../../stores/progress.svelte.js";
  import { terminalLog } from "../../stores/terminalLog.svelte.js";
  import { semantic } from "../../stores/semantic.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { interruptGeneration } from "../../utils/api.js";
  import InfoTip from "./InfoTip.svelte";

  interface Props {
    currentPage: string;
    canUseModelhub: boolean;
    model3dEnabled: boolean;
    onNavigate: (page: string, workspace?: "image" | "video") => void;
    onToggleTheme: () => void;
    onOpenShortcuts: () => void;
  }

  let {
    currentPage,
    canUseModelhub,
    model3dEnabled,
    onNavigate,
    onToggleTheme,
    onOpenShortcuts,
  }: Props = $props();

  let query = $state("");
  let selectedIndex = $state(0);
  let inputEl = $state<HTMLInputElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);

  const isMac =
    typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/i.test(navigator.platform);

  const groupLabelKey: Record<CommandPaletteGroup, string> = {
    navigate: "command_palette.group.navigate",
    model: "command_palette.group.model",
    library: "command_palette.group.library",
    action: "command_palette.group.action",
  };

  function stripModelExt(name: string): string {
    return name.replace(/\.(safetensors|ckpt|pt|bin|gguf)$/i, "");
  }

  const allItems = $derived.by((): CommandPaletteItem[] => {
    if (!shortcuts.commandPaletteOpen) return [];

    const pages = [
      {
        id: "generate",
        label: locale.t("nav.generate"),
        keywords: "image txt2img create",
        active: currentPage === "generate" && generation.mode !== "video",
      },
      {
        id: "generate:video",
        label: locale.t("generation.mode.video"),
        keywords: "video h3 wan ltx",
        active: currentPage === "generate" && generation.mode === "video",
      },
      {
        id: "music",
        label: locale.t("nav.music"),
        keywords: "music audio song",
        active: currentPage === "music",
      },
      ...(model3dEnabled
        ? [
            {
              id: "model3d",
              label: locale.t("nav.model3d_experimental"),
              keywords: "3d mesh splat",
              active: currentPage === "model3d",
            },
          ]
        : []),
      {
        id: "comic",
        label: locale.t("nav.comic"),
        keywords: "comic panels story",
        active: currentPage === "comic",
      },
      {
        id: "scene",
        label: locale.t("nav.scene"),
        keywords: "scene director voice",
        active: currentPage === "scene",
      },
      {
        id: "gallery",
        label: locale.t("nav.gallery"),
        keywords: "outputs images browse",
        active: currentPage === "gallery",
      },
      {
        id: "tagger",
        label: locale.t("nav.tagger"),
        keywords: "interrogate wd14 tags",
        active: currentPage === "tagger",
      },
      ...(canUseModelhub
        ? [
            {
              id: "modelhub",
              label: locale.t("nav.modelhub"),
              keywords: "civitai huggingface download",
              active: currentPage === "modelhub",
            },
          ]
        : []),
      {
        id: "artists",
        label: locale.t("nav.artist_gallery"),
        keywords: "artists animadex characters",
        active: currentPage === "artists",
      },
      {
        id: "settings",
        label: locale.t("nav.settings"),
        keywords: "preferences config shortcuts",
        active: currentPage === "settings",
      },
    ];

    const modelEntries = [];
    if (novelai.apiKeyConfigured || generation.isNovelAi) {
      for (const m of NOVELAI_MODELS) {
        modelEntries.push({
          key: `nai:${m.id}`,
          label: m.label,
          subtitle: "NovelAI",
          badge: m.adult ? locale.t("generation.model.adult_badge") : undefined,
          active: generation.isNovelAi && generation.checkpoint === m.id,
        });
      }
    }
    if (comfyCredits.eligible || generation.isComfyPartner) {
      for (const m of COMFY_PARTNER_IMAGE_MODELS) {
        modelEntries.push({
          key: `partner:${m.id}`,
          label: m.label,
          subtitle: "Comfy Partner",
          badge: m.beta ? locale.t("generation.model.picker_beta_badge") : undefined,
          active: generation.isComfyPartner && generation.checkpoint === m.id,
        });
      }
    }
    for (const dm of models.diffusionModels) {
      modelEntries.push({
        key: `dm:${dm}`,
        label: stripModelExt(dm),
        subtitle: dm,
        active: generation.useSplitModel && generation.diffusionModel === dm,
      });
    }
    for (const cp of models.checkpoints) {
      modelEntries.push({
        key: `cp:${cp}`,
        label: stripModelExt(cp),
        subtitle: cp,
        active: !generation.useSplitModel && !generation.isNovelAi && !generation.isComfyPartner && generation.checkpoint === cp,
      });
    }

    const characters = savedCharacters.characters.map((ch) => ({
      id: ch.id,
      label: ch.name,
      subtitle: `${locale.t("command_palette.sub.character")} / ${ch.architecture}`,
    }));

    const styles = stylesStore.styles.map((st) => ({
      id: st.id,
      label: st.name,
      subtitle: locale.t("command_palette.sub.style"),
      active: stylesStore.isActive(st.id),
    }));

    const chunks = promptPresets.presets.map((chunk) => ({
      id: chunk.id,
      label: chunk.name,
      subtitle: locale.t("command_palette.sub.chunk"),
      active: promptPresets.isActive(chunk.id),
    }));

    const profileItems = profiles.profiles.map((prof) => ({
      id: prof.id,
      label: prof.name,
      subtitle: locale.t("command_palette.sub.profile"),
      active: generationTabs.activeTab?.name === prof.name,
    }));

    const actions = [
      {
        id: "generate",
        kind: "action_generate" as const,
        label: locale.t("command_palette.action.generate"),
        keywords: "run render queue start",
        shortcut: formatCombo(shortcuts.effectiveCombo("generate.submit"), isMac),
      },
      {
        id: "cancel",
        kind: "action_cancel" as const,
        label: locale.t("command_palette.action.cancel"),
        keywords: "stop abort interrupt queue",
        disabled: !progress.isGenerating,
      },
      {
        id: "random_seed",
        kind: "action_random_seed" as const,
        label: locale.t("command_palette.action.random_seed"),
        keywords: "rng shuffle seed -1",
      },
      ...(terminalLog.canView
        ? [
            {
              id: "toggle_logs",
              kind: "action_toggle_logs" as const,
              label: locale.t("command_palette.action.toggle_logs"),
              keywords: "terminal console output logs",
              shortcut: formatCombo(shortcuts.effectiveCombo("global.terminal_log"), isMac),
              active: terminalLog.open,
            },
          ]
        : []),
      {
        id: "image_map",
        kind: "action_open_image_map" as const,
        label: locale.t("command_palette.action.open_image_map"),
        keywords: "clip embeddings semantic map",
        active: semantic.imageMapOpen,
      },
      {
        id: "toggle_theme",
        kind: "action_toggle_theme" as const,
        label: locale.t("command_palette.action.toggle_theme"),
        keywords: "dark light appearance color",
      },
      {
        id: "shortcuts",
        kind: "action_shortcuts" as const,
        label: locale.t("command_palette.action.shortcuts"),
        keywords: "hotkeys keybindings cheat sheet",
        shortcut: formatCombo(shortcuts.effectiveCombo("global.cheat_sheet"), isMac),
      },
    ];

    return buildPaletteItems({
      pages,
      models: modelEntries,
      characters,
      styles,
      chunks,
      profiles: profileItems,
      actions,
    });
  });

  const filteredItems = $derived(filterPaletteItems(allItems, query));
  const groupedItems = $derived(groupPaletteItems(filteredItems));

  // Flattened index lookup matching visual grouped order for keyboard navigation.
  const orderedItems = $derived(groupedItems.flatMap((g) => g.items));

  const flatIndexById = $derived.by(() => {
    const map = new Map<string, number>();
    for (let i = 0; i < orderedItems.length; i++) {
      map.set(orderedItems[i].id, i);
    }
    return map;
  });

  $effect(() => {
    if (shortcuts.commandPaletteOpen) {
      untrack(() => {
        query = "";
        selectedIndex = 0;
      });
      queueMicrotask(() => inputEl?.focus());
    }
  });

  $effect(() => {
    void query;
    selectedIndex = 0;
  });

  $effect(() => {
    if (orderedItems.length === 0) {
      selectedIndex = 0;
    } else if (selectedIndex >= orderedItems.length) {
      selectedIndex = orderedItems.length - 1;
    }
  });

  $effect(() => {
    if (!shortcuts.commandPaletteOpen || !listEl) return;
    const item = orderedItems[selectedIndex];
    if (!item) return;
    const el = listEl.querySelector(`[data-palette-idx="${selectedIndex}"]`);
    if (el instanceof HTMLElement) {
      el.scrollIntoView({ block: "nearest" });
    }
  });

  function close() {
    shortcuts.closeCommandPalette();
  }

  function executeItem(item: CommandPaletteItem) {
    if (item.disabled) return;
    close();

    switch (item.kind) {
      case "navigate": {
        if (item.payload === "generate:video") {
          onNavigate("generate", "video");
        } else if (item.payload === "generate") {
          onNavigate("generate", "image");
        } else if (item.payload) {
          onNavigate(item.payload);
        }
        return;
      }
      case "switch_model": {
        const key = item.payload ?? "";
        if (key.startsWith("nai:")) {
          generation.selectNovelAiModel(key.slice(4));
        } else if (key.startsWith("partner:")) {
          generation.selectComfyPartnerModel(key.slice(8));
        } else if (key.startsWith("dm:")) {
          void generation.selectLocalDiffusionModel(key.slice(3));
        } else if (key.startsWith("cp:")) {
          generation.selectLocalCheckpoint(key.slice(3));
        }
        onNavigate("generate", "image");
        return;
      }
      case "library_character": {
        const char = savedCharacters.characters.find((c) => c.id === item.payload);
        if (!char) return;
        const result = savedCharacters.insert(char, { mode: "add", targetBoxIndex: null });
        const key =
          result === "duplicate"
            ? "characters.toast.already_in_prompt"
            : result === "novelai_character"
              ? "characters.toast.added_character_box"
              : "characters.toast.added_prompt";
        gallery.showToast(
          locale.t(key, { name: char.name, n: "1" }),
          result === "duplicate" ? "info" : "success",
        );
        onNavigate("generate", "image");
        return;
      }
      case "library_style": {
        if (item.payload) {
          stylesStore.toggleActive(item.payload);
        }
        return;
      }
      case "library_chunk": {
        if (!item.payload) return;
        if (promptPresets.isActive(item.payload)) {
          promptPresets.deactivate(item.payload);
        } else {
          promptPresets.activate(item.payload, "append");
        }
        return;
      }
      case "library_profile": {
        const prof = profiles.profiles.find((p) => p.id === item.payload);
        if (!prof) return;
        generationTabs.loadIntoActive(prof.settings, prof.name);
        onNavigate("generate");
        return;
      }
      case "action_generate": {
        if (currentPage !== "generate") {
          onNavigate("generate");
          setTimeout(() => window.dispatchEvent(new CustomEvent("mooshie:palette-generate")), 40);
        } else {
          window.dispatchEvent(new CustomEvent("mooshie:palette-generate"));
        }
        return;
      }
      case "action_cancel": {
        if (!progress.isGenerating) return;
        if (currentPage === "generate") {
          window.dispatchEvent(new CustomEvent("mooshie:palette-cancel"));
        } else {
          const promptId = progress.activePromptId ?? progress.pendingPrompts[0]?.promptId;
          void interruptGeneration(promptId ?? undefined);
          if (promptId) progress.removePrompt(promptId);
        }
        return;
      }
      case "action_random_seed": {
        generation.seed = "-1";
        generation.saveSettings();
        gallery.showToast(locale.t("command_palette.toast.seed_randomized"), "info");
        return;
      }
      case "action_toggle_logs": {
        if (terminalLog.canView) {
          terminalLog.toggle();
        }
        return;
      }
      case "action_open_image_map": {
        onNavigate("gallery");
        void semantic.openImageMap();
        return;
      }
      case "action_toggle_theme": {
        onToggleTheme();
        return;
      }
      case "action_shortcuts": {
        onOpenShortcuts();
        return;
      }
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (!shortcuts.commandPaletteOpen) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (orderedItems.length > 0) {
        selectedIndex = (selectedIndex + 1) % orderedItems.length;
      }
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (orderedItems.length > 0) {
        selectedIndex = (selectedIndex - 1 + orderedItems.length) % orderedItems.length;
      }
      return;
    }
    if (e.key === "Home") {
      e.preventDefault();
      selectedIndex = 0;
      return;
    }
    if (e.key === "End") {
      e.preventDefault();
      selectedIndex = Math.max(0, orderedItems.length - 1);
      return;
    }
    if (e.key === "Enter") {
      const target = orderedItems[selectedIndex];
      if (target && !target.disabled) {
        e.preventDefault();
        executeItem(target);
      }
    }
  }
</script>

{#if shortcuts.commandPaletteOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    data-modal-open="true"
    role="dialog"
    aria-modal="true"
    aria-label={locale.t("command_palette.title")}
    tabindex="-1"
    class="fixed inset-0 z-[260] flex items-start justify-center bg-black/65 pt-[12vh] px-4 backdrop-blur-[1px]"
    onclick={(e) => {
      if (e.target === e.currentTarget) close();
    }}
    onkeydown={handleKeydown}
  >
    <div class="flex w-full max-w-xl max-h-[70vh] flex-col overflow-hidden rounded-xl border border-neutral-800 bg-neutral-900 shadow-2xl">
      <div class="flex items-center gap-2 border-b border-neutral-800 px-3.5 py-2.5">
        <svg
          xmlns="http://www.w3.org/2000/svg"
          class="h-4 w-4 shrink-0 text-neutral-400"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <circle cx="11" cy="11" r="8" />
          <path d="m21 21-4.3-4.3" />
        </svg>
        <input
          bind:this={inputEl}
          type="text"
          bind:value={query}
          placeholder={locale.t("command_palette.search_placeholder")}
          class="min-w-0 flex-1 bg-transparent text-sm text-neutral-100 placeholder-neutral-500 focus:outline-none"
        />
        <span class="shrink-0 text-[11px] text-neutral-500 tabular-nums">
          {orderedItems.length}
        </span>
        <InfoTip text={locale.t("command_palette.tip")} />
      </div>

      <div
        bind:this={listEl}
        role="listbox"
        aria-label={locale.t("command_palette.title")}
        class="min-h-0 flex-1 overflow-y-auto [scrollbar-gutter:stable] p-2 space-y-3"
      >
        {#if groupedItems.length === 0}
          <div class="py-10 text-center text-xs text-neutral-500">
            {locale.t("command_palette.empty")}
          </div>
        {:else}
          {#each groupedItems as group (group.group)}
            <div>
              <div class="px-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-neutral-500">
                {locale.t(groupLabelKey[group.group])}
              </div>
              <ul class="space-y-0.5">
                {#each group.items as item (item.id)}
                  {@const idx = flatIndexById.get(item.id) ?? -1}
                  {@const isSelected = idx === selectedIndex}
                  <li>
                    <button
                      type="button"
                      role="option"
                      aria-selected={isSelected}
                      disabled={item.disabled}
                      data-palette-idx={idx}
                      onmouseenter={() => {
                        if (idx >= 0) selectedIndex = idx;
                      }}
                      onclick={() => executeItem(item)}
                      class="flex w-full items-center justify-between gap-3 rounded-lg px-2.5 py-1.5 text-left transition-colors {item.disabled
                        ? 'opacity-40 cursor-not-allowed'
                        : isSelected
                          ? 'bg-indigo-600/20 text-neutral-100'
                          : 'text-neutral-300 hover:bg-neutral-800/70'}"
                    >
                      <div class="min-w-0 flex-1 flex items-center gap-2">
                        {#if item.active}
                          <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-indigo-400" aria-hidden="true"></span>
                        {/if}
                        <span class="truncate text-xs font-medium">{item.label}</span>
                        {#if item.subtitle}
                          <span class="truncate text-[11px] text-neutral-500">{item.subtitle}</span>
                        {/if}
                      </div>
                      <div class="flex shrink-0 items-center gap-1.5">
                        {#if item.badge}
                          <span class="rounded border border-neutral-700/80 bg-neutral-800/80 px-1.5 py-0.5 text-[10px] text-neutral-300">
                            {item.badge}
                          </span>
                        {/if}
                        {#if item.shortcut}
                          <div class="flex items-center gap-0.5 tabular-nums">
                            {#each splitComboParts(item.shortcut, isMac) as part}
                              <kbd class="rounded border border-neutral-700 bg-neutral-800 px-1.5 py-0.5 font-mono text-[10px] text-neutral-200">
                                {part}
                              </kbd>
                            {/each}
                          </div>
                        {/if}
                      </div>
                    </button>
                  </li>
                {/each}
              </ul>
            </div>
          {/each}
        {/if}
      </div>
    </div>
  </div>
{/if}
