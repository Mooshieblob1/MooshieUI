<script lang="ts">
  import type { Snippet } from "svelte";

  export interface ContextMenuItem {
    label: string;
    icon?: Snippet;
    action?: () => void;
    separator?: boolean;
    destructive?: boolean;
    /** Shown greyed out; clicking does nothing. */
    disabled?: boolean;
    /** Right-aligned hint, e.g. a keyboard shortcut. */
    hint?: string;
    /** Optional nested submenu items shown on hover or click. */
    children?: ContextMenuItem[];
  }

  interface Props {
    items: ContextMenuItem[];
    x: number;
    y: number;
    visible: boolean;
    onclose: () => void;
  }

  let { items, x, y, visible, onclose }: Props = $props();

  let menuEl: HTMLDivElement | undefined = $state();
  let submenuEl: HTMLDivElement | undefined = $state();
  let openSubmenuIndex = $state<number | null>(null);
  let submenuRowTop = $state(0);

  // Clamp position to viewport
  const clampedX = $derived.by(() => {
    if (!menuEl) return x;
    const w = menuEl.offsetWidth;
    return Math.min(x, window.innerWidth - w - 8);
  });
  const clampedY = $derived.by(() => {
    if (!menuEl) return y;
    const h = menuEl.offsetHeight;
    return Math.min(y, window.innerHeight - h - 8);
  });

  const activeSubmenuItems = $derived(
    openSubmenuIndex !== null ? items[openSubmenuIndex]?.children ?? null : null,
  );
  const submenuOpenLeft = $derived.by(() => {
    if (!menuEl || !activeSubmenuItems) return false;
    const subW = submenuEl?.offsetWidth ?? 200;
    return clampedX + menuEl.offsetWidth + subW > window.innerWidth - 8;
  });
  const submenuTop = $derived.by(() => {
    const base = submenuRowTop - 4;
    if (!submenuEl) return Math.max(-clampedY + 8, base);
    const maxTop = window.innerHeight - submenuEl.offsetHeight - clampedY - 8;
    return Math.max(-clampedY + 8, Math.min(base, maxTop));
  });

  // Portal the menu to <body> so `position: fixed` resolves against the viewport.
  // Rendered inline, a transformed/`will-change-transform` ancestor (the generation
  // panels) becomes the containing block, which shifts the menu right of the cursor
  // and lets the panel's `overflow-hidden` clip it (#421 follow-up).
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onclose();
    }
  }

  function handleClickOutside(e: MouseEvent) {
    if (menuEl && !menuEl.contains(e.target as Node)) {
      onclose();
    }
  }

  $effect(() => {
    if (visible) {
      document.addEventListener("click", handleClickOutside, true);
      document.addEventListener("keydown", handleKeydown);
      window.addEventListener("scroll", onclose, true);
      window.addEventListener("blur", onclose);
      return () => {
        document.removeEventListener("click", handleClickOutside, true);
        document.removeEventListener("keydown", handleKeydown);
        window.removeEventListener("scroll", onclose, true);
        window.removeEventListener("blur", onclose);
      };
    }
    openSubmenuIndex = null;
  });
</script>

{#if visible}
  <div
    bind:this={menuEl}
    use:portal
    class="fixed z-[100] min-w-[180px] bg-neutral-800 border border-neutral-700 rounded-lg shadow-xl py-1 select-none"
    style="left: {clampedX}px; top: {clampedY}px;"
    role="menu"
  >
    {#each items as item, idx}
      {@const hasChildren = !!item.children?.length}
      {#if item.separator}
        <div class="h-px bg-neutral-700 my-1"></div>
      {/if}
      <button
        class="w-full px-3 py-1.5 text-left text-sm flex items-center gap-2 transition-colors {item.disabled ? 'text-neutral-500 cursor-default' : item.destructive ? 'text-red-400 hover:bg-red-500/10' : hasChildren && openSubmenuIndex === idx ? 'bg-neutral-700 text-neutral-100' : 'text-neutral-200 hover:bg-neutral-700'}"
        onmouseenter={(e) => {
          if (hasChildren && !item.disabled) {
            openSubmenuIndex = idx;
            submenuRowTop = e.currentTarget.offsetTop;
          } else {
            openSubmenuIndex = null;
          }
        }}
        onclick={(e) => {
          if (item.disabled) return;
          if (hasChildren) {
            submenuRowTop = e.currentTarget.offsetTop;
            openSubmenuIndex = openSubmenuIndex === idx ? null : idx;
            return;
          }
          item.action?.();
          onclose();
        }}
        disabled={item.disabled}
        role="menuitem"
        aria-haspopup={hasChildren ? "menu" : undefined}
        aria-expanded={hasChildren ? openSubmenuIndex === idx : undefined}
      >
        {#if item.icon}
          <span class="w-4 h-4 flex items-center justify-center shrink-0">
            {@render item.icon()}
          </span>
        {/if}
        <span class="flex-1">{item.label}</span>
        {#if item.hint}
          <span class="text-xs text-neutral-500 tabular-nums">{item.hint}</span>
        {/if}
        {#if hasChildren}
          <svg class="w-3.5 h-3.5 text-neutral-400 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <polyline points="9 18 15 12 9 6" />
          </svg>
        {/if}
      </button>
    {/each}

    {#if activeSubmenuItems}
      <div
        bind:this={submenuEl}
        class="absolute z-[101] min-w-[200px] max-w-[300px] max-h-[60vh] overflow-y-auto bg-neutral-800 border border-neutral-700 rounded-lg shadow-xl py-1 select-none"
        style="{submenuOpenLeft ? 'right: calc(100% - 2px);' : 'left: calc(100% - 2px);'} top: {submenuTop}px;"
        role="menu"
      >
        {#each activeSubmenuItems as child}
          {#if child.separator}
            <div class="h-px bg-neutral-700 my-1"></div>
          {/if}
          <button
            class="w-full px-3 py-1.5 text-left text-sm flex items-center gap-2 transition-colors {child.disabled ? 'text-neutral-500 cursor-default' : child.destructive ? 'text-red-400 hover:bg-red-500/10' : 'text-neutral-200 hover:bg-neutral-700'}"
            onclick={() => { if (child.disabled) return; child.action?.(); onclose(); }}
            disabled={child.disabled}
            role="menuitem"
          >
            {#if child.icon}
              <span class="w-4 h-4 flex items-center justify-center shrink-0">
                {@render child.icon()}
              </span>
            {/if}
            <span class="flex-1 truncate">{child.label}</span>
            {#if child.hint}
              <span class="text-xs text-neutral-500 tabular-nums shrink-0">{child.hint}</span>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>
{/if}
