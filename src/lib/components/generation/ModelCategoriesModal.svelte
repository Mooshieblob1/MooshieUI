<script lang="ts">
  import { portal } from "../../utils/portal.js";
  import { modelCategories } from "../../stores/modelCategories.svelte.js";
  import {
    MODEL_CATEGORY_PALETTE,
    categoryContrastText,
    type ModelCategoryTag,
  } from "../../utils/modelCategorySearch.js";
  import { locale } from "../../stores/locale.svelte.js";
  import InfoTip from "../ui/InfoTip.svelte";

  interface Props {
    onclose: () => void;
  }

  let { onclose }: Props = $props();

  let newName = $state("");
  let newColor = $state<string>(modelCategories.nextSuggestedColor);

  let editingId = $state<string | null>(null);
  let editName = $state("");
  let editColor = $state<string>(MODEL_CATEGORY_PALETTE[0]);

  let draggedId = $state<string | null>(null);
  let dragOverId = $state<string | null>(null);

  function createCategory() {
    const created = modelCategories.createCategory(newName, newColor);
    if (!created) return;
    newName = "";
    newColor = modelCategories.nextSuggestedColor;
  }

  function startEdit(cat: ModelCategoryTag) {
    editingId = cat.id;
    editName = cat.name;
    editColor = cat.color;
  }

  function commitEdit() {
    if (!editingId) return;
    modelCategories.renameCategory(editingId, editName);
    modelCategories.setCategoryColor(editingId, editColor);
    editingId = null;
  }

  function cancelEdit() {
    editingId = null;
  }

  function handleDragStart(e: DragEvent, id: string) {
    if (editingId === id) {
      e.preventDefault();
      return;
    }
    draggedId = id;
    dragOverId = id;
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("text/plain", id);
    }
  }

  function handleDragOver(e: DragEvent, targetId: string) {
    if (!draggedId) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    if (dragOverId !== targetId) dragOverId = targetId;
  }

  function handleDrop(e: DragEvent, targetId: string) {
    e.preventDefault();
    const sourceId = draggedId;
    draggedId = null;
    dragOverId = null;
    if (!sourceId || sourceId === targetId) return;
    const ids = modelCategories.categories.map((c) => c.id);
    const fromIdx = ids.indexOf(sourceId);
    const toIdx = ids.indexOf(targetId);
    if (fromIdx === -1 || toIdx === -1) return;
    const next = [...ids];
    const [moved] = next.splice(fromIdx, 1);
    next.splice(toIdx, 0, moved);
    modelCategories.reorderCategories(next);
  }

  function handleDragEnd() {
    draggedId = null;
    dragOverId = null;
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (editingId) {
      cancelEdit();
      return;
    }
    onclose();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div
  use:portal
  data-modal-open
  class="fixed inset-0 z-[250] flex items-center justify-center bg-black/75 p-4 backdrop-blur-xs"
  role="dialog"
  aria-modal="true"
  aria-label={locale.t("model_categories.modal_title")}
>
  <button
    type="button"
    class="absolute inset-0 h-full w-full cursor-default"
    aria-label={locale.t("common.close")}
    onclick={onclose}
  ></button>

  <div class="relative z-10 flex max-h-[85vh] w-full max-w-lg flex-col overflow-hidden rounded-xl border border-neutral-700 bg-neutral-900 shadow-2xl">
    <div class="flex items-center justify-between gap-2 border-b border-neutral-800 px-4 py-3">
      <div class="flex min-w-0 items-center gap-1.5">
        <h2 class="truncate text-sm font-semibold text-neutral-100">
          {locale.t("model_categories.modal_title")}
        </h2>
        <InfoTip text={locale.t("model_categories.modal_tip")} />
      </div>
      <button
        type="button"
        class="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg text-neutral-400 transition-colors hover:bg-neutral-800 hover:text-neutral-100 cursor-pointer"
        title={locale.t("common.close")}
        aria-label={locale.t("common.close")}
        onclick={onclose}
      >✕</button>
    </div>

    <div class="border-b border-neutral-800 bg-neutral-950/50 p-3 space-y-2.5">
      <div class="flex items-center gap-2">
        <input
          type="text"
          bind:value={newName}
          placeholder={locale.t("model_categories.new_placeholder")}
          aria-label={locale.t("model_categories.new_placeholder")}
          onkeydown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              createCategory();
            }
          }}
          class="min-w-0 flex-1 rounded-lg border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs text-neutral-100 placeholder-neutral-500 focus:border-indigo-500 focus:outline-none"
        />
        <button
          type="button"
          disabled={!newName.trim()}
          onclick={createCategory}
          class="shrink-0 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white transition-colors hover:bg-indigo-500 disabled:cursor-not-allowed disabled:opacity-40 cursor-pointer"
        >
          {locale.t("model_categories.create")}
        </button>
      </div>

      <div class="flex flex-wrap items-center gap-1.5">
        <span class="text-[10px] uppercase tracking-wide text-neutral-500 mr-1">
          {locale.t("model_categories.color_label")}
        </span>
        {#each MODEL_CATEGORY_PALETTE as swatch (swatch)}
          <button
            type="button"
            aria-label={locale.t("model_categories.pick_color", { color: swatch })}
            aria-pressed={newColor === swatch}
            onclick={() => (newColor = swatch)}
            class="h-5 w-5 rounded-full border transition-transform hover:scale-110 cursor-pointer {newColor === swatch
              ? 'border-white ring-2 ring-white/50 scale-110'
              : 'border-neutral-700'}"
            style="background-color: {swatch};"
          ></button>
        {/each}
      </div>
    </div>

    <div class="min-h-0 flex-1 overflow-y-auto p-3">
      {#if modelCategories.categories.length === 0}
        <div class="py-8 text-center text-xs text-neutral-500">
          {locale.t("model_categories.empty")}
        </div>
      {:else}
        <ul class="space-y-1.5">
          {#each modelCategories.categories as cat, idx (cat.id)}
            {@const count = modelCategories.totalAssignedCount(cat.id)}
            {@const isEditing = editingId === cat.id}
            {@const isDropTarget = dragOverId === cat.id && draggedId && draggedId !== cat.id}
            <li
              draggable={!isEditing}
              ondragstart={(e) => handleDragStart(e, cat.id)}
              ondragover={(e) => handleDragOver(e, cat.id)}
              ondrop={(e) => handleDrop(e, cat.id)}
              ondragend={handleDragEnd}
              class="rounded-lg border px-2.5 py-2 transition-colors {isDropTarget
                ? 'border-indigo-500 bg-indigo-500/10'
                : 'border-neutral-800 bg-neutral-950/60'}"
            >
              {#if isEditing}
                <div class="space-y-2">
                  <div class="flex items-center gap-1.5">
                    <input
                      type="text"
                      bind:value={editName}
                      aria-label={locale.t("model_categories.rename")}
                      onkeydown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          commitEdit();
                        } else if (e.key === "Escape") {
                          e.preventDefault();
                          e.stopPropagation();
                          cancelEdit();
                        }
                      }}
                      class="min-w-0 flex-1 rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
                    />
                    <button
                      type="button"
                      onclick={commitEdit}
                      disabled={!editName.trim()}
                      class="shrink-0 rounded border border-emerald-600/70 bg-emerald-950/40 px-2 py-1 text-[11px] text-emerald-300 hover:bg-emerald-900/50 disabled:opacity-40 cursor-pointer"
                    >
                      {locale.t("model_categories.save")}
                    </button>
                    <button
                      type="button"
                      onclick={cancelEdit}
                      class="shrink-0 rounded border border-neutral-700 px-2 py-1 text-[11px] text-neutral-400 hover:text-neutral-200 cursor-pointer"
                    >
                      {locale.t("model_categories.cancel")}
                    </button>
                  </div>
                  <div class="flex flex-wrap items-center gap-1.5">
                    {#each MODEL_CATEGORY_PALETTE as swatch (swatch)}
                      <button
                        type="button"
                        aria-label={locale.t("model_categories.pick_color", { color: swatch })}
                        aria-pressed={editColor === swatch}
                        onclick={() => (editColor = swatch)}
                        class="h-4 w-4 rounded-full border transition-transform hover:scale-110 cursor-pointer {editColor === swatch
                          ? 'border-white ring-2 ring-white/50 scale-110'
                          : 'border-neutral-700'}"
                        style="background-color: {swatch};"
                      ></button>
                    {/each}
                  </div>
                </div>
              {:else}
                <div class="flex items-center gap-2">
                  <span
                    class="cursor-grab text-neutral-600 hover:text-neutral-400 select-none shrink-0"
                    title={locale.t("model_categories.drag_hint")}
                    aria-hidden="true"
                  >⋮⋮</span>
                  <button
                    type="button"
                    onclick={() => startEdit(cat)}
                    title={locale.t("model_categories.rename")}
                    class="min-w-0 flex-1 flex items-center gap-2 text-left cursor-pointer"
                  >
                    <span
                      class="inline-flex max-w-full items-center truncate rounded-full px-2 py-0.5 text-[11px] font-medium"
                      style="background-color: {cat.color}; color: {categoryContrastText(cat.color)};"
                    >
                      {cat.name}
                    </span>
                  </button>
                  <span
                    class="shrink-0 rounded bg-neutral-800 px-1.5 py-0.5 text-[10px] tabular-nums text-neutral-400"
                    title={locale.t("model_categories.assigned_count", { count: String(count) })}
                  >
                    {count}
                  </span>
                  <div class="flex items-center gap-0.5 shrink-0">
                    <button
                      type="button"
                      disabled={idx === 0}
                      onclick={() => modelCategories.moveCategory(cat.id, -1)}
                      title={locale.t("model_categories.move_up")}
                      aria-label={locale.t("model_categories.move_up")}
                      class="rounded p-1 text-neutral-400 transition-colors hover:bg-neutral-800 hover:text-neutral-100 disabled:opacity-30 cursor-pointer"
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="18 15 12 9 6 15"/></svg>
                    </button>
                    <button
                      type="button"
                      disabled={idx === modelCategories.categories.length - 1}
                      onclick={() => modelCategories.moveCategory(cat.id, 1)}
                      title={locale.t("model_categories.move_down")}
                      aria-label={locale.t("model_categories.move_down")}
                      class="rounded p-1 text-neutral-400 transition-colors hover:bg-neutral-800 hover:text-neutral-100 disabled:opacity-30 cursor-pointer"
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
                    </button>
                  </div>
                  <button
                    type="button"
                    onclick={() => startEdit(cat)}
                    class="shrink-0 rounded border border-neutral-700 px-2 py-0.5 text-[11px] text-neutral-300 transition-colors hover:border-indigo-500 hover:text-indigo-300 cursor-pointer"
                  >
                    {locale.t("model_categories.rename")}
                  </button>
                  <button
                    type="button"
                    onclick={() => modelCategories.deleteCategory(cat.id)}
                    class="shrink-0 rounded border border-neutral-700 px-2 py-0.5 text-[11px] text-neutral-300 transition-colors hover:border-red-500 hover:text-red-300 cursor-pointer"
                  >
                    {locale.t("model_categories.delete")}
                  </button>
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
</div>
