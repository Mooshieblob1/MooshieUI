<script lang="ts">
  import { tick } from "svelte";
  import { locale } from "../../stores/locale.svelte.js";

  interface Props {
    id: string;
    label: string;
    value: string;
    models: string[];
    loading: boolean;
    loaded: boolean;
    error: string | null;
    disabled: boolean;
    placeholder: string;
    onsave: (model: string) => void;
    onload: () => Promise<string[]>;
  }

  let {
    id,
    label,
    value,
    models,
    loading,
    loaded,
    error,
    disabled,
    placeholder,
    onsave,
    onload,
  }: Props = $props();

  let rootEl = $state<HTMLDivElement | null>(null);
  let listEl = $state<HTMLDivElement | null>(null);
  let inputEl = $state<HTMLInputElement | null>(null);

  let draft = $state("");
  let open = $state(false);
  let filtering = $state(false);
  let highlightedIndex = $state(-1);

  $effect(() => {
    draft = value;
  });

  const visibleModels = $derived.by(() => {
    if (!filtering) return models;
    const terms = draft
      .trim()
      .toLowerCase()
      .split(/\s+/)
      .filter(Boolean);
    if (terms.length === 0) return models;
    return models.filter((m) => {
      const lower = m.toLowerCase();
      return terms.every((t) => lower.includes(t));
    });
  });

  $effect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node) || !rootEl?.contains(target)) {
        open = false;
      }
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => document.removeEventListener("pointerdown", onPointerDown);
  });

  async function scrollActiveIntoView() {
    await tick();
    const container = listEl;
    if (!container) return;
    const target =
      container.querySelector<HTMLElement>('[data-highlighted="true"]') ??
      container.querySelector<HTMLElement>('[data-selected="true"]');
    target?.scrollIntoView({ block: "nearest" });
  }

  async function handleLoadClick() {
    if (disabled || loading) return;
    const next = await onload();
    filtering = false;
    open = true;
    const activeIdx = next.indexOf(value);
    highlightedIndex = activeIdx >= 0 ? activeIdx : next.length > 0 ? 0 : -1;
    await scrollActiveIntoView();
    inputEl?.focus();
  }

  async function handleToggleList() {
    if (disabled) return;
    if (open) {
      open = false;
      return;
    }
    let list = models;
    if (!loaded && models.length === 0 && !loading) {
      list = await onload();
    }
    filtering = false;
    open = true;
    const activeIdx = list.indexOf(draft.trim()) >= 0 ? list.indexOf(draft.trim()) : list.indexOf(value);
    highlightedIndex = activeIdx >= 0 ? activeIdx : list.length > 0 ? 0 : -1;
    await scrollActiveIntoView();
    inputEl?.focus();
  }

  function pickModel(model: string) {
    draft = model;
    open = false;
    filtering = false;
    highlightedIndex = -1;
    onsave(model);
  }

  function commitDraft() {
    const trimmed = draft.trim();
    if (trimmed !== value) {
      onsave(trimmed);
    }
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (!open) {
        void handleToggleList();
        return;
      }
      if (visibleModels.length > 0) {
        highlightedIndex = (highlightedIndex + 1) % visibleModels.length;
        void scrollActiveIntoView();
      }
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) {
        void handleToggleList();
        return;
      }
      if (visibleModels.length > 0) {
        highlightedIndex =
          highlightedIndex <= 0 ? visibleModels.length - 1 : highlightedIndex - 1;
        void scrollActiveIntoView();
      }
      return;
    }
    if (event.key === "Enter") {
      if (open && highlightedIndex >= 0 && highlightedIndex < visibleModels.length) {
        event.preventDefault();
        pickModel(visibleModels[highlightedIndex]);
        return;
      }
      open = false;
      commitDraft();
      return;
    }
    if (event.key === "Escape" && open) {
      event.preventDefault();
      event.stopPropagation();
      open = false;
    }
  }
</script>

<div bind:this={rootEl} class="relative">
  <div class="flex items-center justify-between gap-2 mb-1">
    <label for={id} class="text-xs text-neutral-400">{label}</label>
    <div class="flex items-center gap-1.5">
      {#if models.length > 0}
        <span class="rounded bg-neutral-800 px-1.5 py-0.5 text-[10px] tabular-nums text-neutral-400">
          {models.length}
        </span>
      {/if}
      <button
        type="button"
        class="inline-flex items-center gap-1 rounded border border-neutral-700 px-1.5 py-0.5 text-[10px] text-neutral-300 hover:bg-neutral-800 disabled:opacity-40 cursor-pointer"
        disabled={disabled || loading}
        onclick={() => void handleLoadClick()}
      >
        {#if loading}
          <span class="h-2.5 w-2.5 animate-spin rounded-full border border-neutral-400 border-t-transparent"></span>
          <span>{locale.t("settings.prompt_assistant.loading_models")}</span>
        {:else}
          <span>{locale.t("settings.prompt_assistant.load_models")}</span>
        {/if}
      </button>
    </div>
  </div>

  <div class="relative flex items-center">
    <input
      {id}
      bind:this={inputEl}
      type="text"
      bind:value={draft}
      {disabled}
      {placeholder}
      autocomplete="off"
      spellcheck="false"
      role="combobox"
      aria-expanded={open}
      aria-controls={`${id}-listbox`}
      aria-autocomplete="list"
      oninput={() => {
        filtering = true;
        if (models.length > 0) open = true;
        highlightedIndex = 0;
      }}
      onblur={() => {
        commitDraft();
      }}
      onkeydown={handleKeydown}
      class="w-full bg-neutral-800 border border-neutral-700 rounded-lg pl-2 pr-8 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
    />
    <button
      type="button"
      {disabled}
      aria-expanded={open}
      aria-label={locale.t("settings.prompt_assistant.toggle_model_list")}
      title={locale.t("settings.prompt_assistant.toggle_model_list")}
      onmousedown={(e) => e.preventDefault()}
      onclick={() => void handleToggleList()}
      class="absolute right-1 flex h-6 w-6 items-center justify-center rounded text-neutral-400 hover:bg-neutral-700/70 hover:text-neutral-200 disabled:opacity-40 cursor-pointer"
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="h-3.5 w-3.5 transition-transform {open ? 'rotate-180' : ''}"
        viewBox="0 0 20 20"
        fill="currentColor"
        aria-hidden="true"
      >
        <path
          fill-rule="evenodd"
          d="M5.23 7.21a.75.75 0 011.06.02L10 11.168l3.71-3.938a.75.75 0 111.08 1.04l-4.25 4.5a.75.75 0 01-1.08 0l-4.25-4.5a.75.75 0 01.02-1.06z"
          clip-rule="evenodd"
        />
      </svg>
    </button>
  </div>

  {#if open}
    <div
      id={`${id}-listbox`}
      role="listbox"
      bind:this={listEl}
      class="absolute left-0 right-0 top-full z-50 mt-1 max-h-60 overflow-y-auto rounded-lg border border-neutral-700 bg-neutral-900 py-1 shadow-2xl"
    >
      {#if loading}
        <div class="px-3 py-2 text-xs text-neutral-400">
          {locale.t("settings.prompt_assistant.loading_models")}
        </div>
      {:else if visibleModels.length === 0}
        <div class="px-3 py-2 text-xs text-neutral-500">
          {locale.t("settings.prompt_assistant.no_models_found")}
        </div>
      {:else}
        {#each visibleModels as model, index (model)}
          {@const selected = model === value}
          {@const highlighted = index === highlightedIndex}
          <button
            type="button"
            role="option"
            aria-selected={selected}
            data-selected={selected ? "true" : undefined}
            data-highlighted={highlighted ? "true" : undefined}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => pickModel(model)}
            class="flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left text-xs transition-colors cursor-pointer {highlighted
              ? 'bg-indigo-600/25 text-indigo-100'
              : selected
                ? 'bg-neutral-800/80 text-indigo-300'
                : 'text-neutral-200 hover:bg-neutral-800'}"
          >
            <span class="min-w-0 truncate font-mono">{model}</span>
            {#if selected}
              <span class="shrink-0 text-[11px] font-semibold text-indigo-300">✓</span>
            {/if}
          </button>
        {/each}
      {/if}
    </div>
  {/if}

  {#if error}
    <p class="text-[10px] text-red-400 mt-1 break-words">{error}</p>
  {/if}
</div>
