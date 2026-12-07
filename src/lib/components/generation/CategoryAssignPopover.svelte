<script lang="ts">
  import { portal } from "../../utils/portal.js";
  import {
    modelCategories,
    type ModelCategoryTarget,
  } from "../../stores/modelCategories.svelte.js";
  import { categoryContrastText } from "../../utils/modelCategorySearch.js";
  import { locale } from "../../stores/locale.svelte.js";

  export interface CategoryAssignItem extends ModelCategoryTarget {
    label?: string;
  }

  interface Props {
    items: readonly CategoryAssignItem[];
    x?: number;
    y?: number;
    anchorRect?: { left: number; top: number; right: number; bottom: number } | null;
    onclose: () => void;
    onmanage?: () => void;
  }

  let {
    items,
    x = 0,
    y = 0,
    anchorRect = null,
    onclose,
    onmanage,
  }: Props = $props();

  let cardEl = $state<HTMLDivElement | null>(null);

  const position = $derived.by(() => {
    const winW = typeof window !== "undefined" ? window.innerWidth : 1024;
    const winH = typeof window !== "undefined" ? window.innerHeight : 768;
    const cardW = cardEl?.offsetWidth ?? 260;
    const cardH = cardEl?.offsetHeight ?? 280;
    const margin = 8;

    let desiredLeft = x;
    let desiredTop = y;
    if (anchorRect) {
      desiredLeft = anchorRect.left;
      desiredTop = anchorRect.bottom + 4;
      if (desiredTop + cardH > winH - margin && anchorRect.top - cardH - 4 >= margin) {
        desiredTop = anchorRect.top - cardH - 4;
      }
    }

    const left = Math.max(margin, Math.min(desiredLeft, winW - cardW - margin));
    const top = Math.max(margin, Math.min(desiredTop, winH - cardH - margin));
    return { left, top };
  });

  const headerTitle = $derived.by(() => {
    if (items.length === 1) {
      const item = items[0];
      return item.label || item.filename.split(/[\\/]/).pop() || item.filename;
    }
    return locale.t("model_categories.set_for_count", { count: String(items.length) });
  });

  const hasAnyAssignment = $derived(
    items.some((item) => modelCategories.categoriesFor(item.kind, item.filename).length > 0),
  );

  function assignedCountForCategory(categoryId: string): number {
    let count = 0;
    for (const item of items) {
      if (modelCategories.hasCategory(item.kind, item.filename, categoryId)) count++;
    }
    return count;
  }

  function toggleCategory(categoryId: string) {
    if (items.length === 0) return;
    if (items.length === 1) {
      modelCategories.toggleAssignment(items[0].kind, items[0].filename, categoryId);
      return;
    }
    const allAssigned = assignedCountForCategory(categoryId) === items.length;
    modelCategories.setAssignmentsBulk(items, categoryId, !allAssigned);
  }

  function clearAll() {
    modelCategories.replaceAssignmentsBulk(items, []);
  }

  function openManage() {
    onclose();
    if (onmanage) onmanage();
    else modelCategories.openModal();
  }

  function setIndeterminate(node: HTMLInputElement, value: boolean) {
    node.indeterminate = value;
    return {
      update(next: boolean) {
        node.indeterminate = next;
      },
    };
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopImmediatePropagation();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div
  use:portal
  class="fixed inset-0 z-[240]"
  role="dialog"
  aria-modal="true"
  aria-label={locale.t("model_categories.set_categories")}
>
  <button
    type="button"
    class="absolute inset-0 h-full w-full cursor-default"
    aria-label={locale.t("common.close")}
    onclick={onclose}
  ></button>

  <div
    bind:this={cardEl}
    class="fixed z-10 flex w-64 flex-col overflow-hidden rounded-xl border border-neutral-700 bg-neutral-900 shadow-2xl"
    style="left: {position.left}px; top: {position.top}px;"
  >
    <div class="flex items-center justify-between gap-2 border-b border-neutral-800 px-3 py-2">
      <span class="min-w-0 truncate text-xs font-semibold text-neutral-100" title={headerTitle}>
        {headerTitle}
      </span>
      <button
        type="button"
        onclick={onclose}
        class="flex h-5 w-5 shrink-0 items-center justify-center rounded text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100 cursor-pointer"
        aria-label={locale.t("common.close")}
      >✕</button>
    </div>

    <div class="max-h-60 overflow-y-auto p-1.5">
      {#if modelCategories.categories.length === 0}
        <div class="px-2 py-4 text-center text-xs text-neutral-500">
          {locale.t("model_categories.empty")}
        </div>
      {:else}
        <div class="space-y-0.5">
          {#each modelCategories.categories as cat (cat.id)}
            {@const count = assignedCountForCategory(cat.id)}
            {@const allAssigned = items.length > 0 && count === items.length}
            {@const someAssigned = count > 0 && count < items.length}
            <label class="flex cursor-pointer items-center gap-2 rounded-lg px-2 py-1.5 text-xs transition-colors hover:bg-neutral-800">
              <input
                type="checkbox"
                class="accent-indigo-500 shrink-0"
                checked={allAssigned}
                use:setIndeterminate={someAssigned}
                onchange={() => toggleCategory(cat.id)}
              />
              <span
                class="inline-flex min-w-0 max-w-full truncate rounded-full px-2 py-0.5 text-[10px] font-medium"
                style="background-color: {cat.color}; color: {categoryContrastText(cat.color)};"
              >
                {cat.name}
              </span>
              {#if someAssigned}
                <span class="ml-auto shrink-0 text-[10px] tabular-nums text-neutral-400">
                  {count}/{items.length}
                </span>
              {/if}
            </label>
          {/each}
        </div>
      {/if}
    </div>

    <div class="flex items-center justify-between gap-2 border-t border-neutral-800 bg-neutral-950/60 px-2.5 py-2">
      <button
        type="button"
        onclick={openManage}
        class="text-[11px] font-medium text-indigo-400 transition-colors hover:text-indigo-300 cursor-pointer"
      >
        {locale.t("model_categories.manage_button")}
      </button>
      {#if hasAnyAssignment}
        <button
          type="button"
          onclick={clearAll}
          class="text-[11px] text-neutral-400 transition-colors hover:text-red-300 cursor-pointer"
        >
          {locale.t("model_categories.clear_assigned")}
        </button>
      {/if}
    </div>
  </div>
</div>
