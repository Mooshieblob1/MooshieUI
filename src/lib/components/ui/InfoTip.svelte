<script lang="ts">
  import { accessibility } from "../../stores/accessibility.svelte.js";
  import { portal } from "../../utils/portal.js";

  interface Props {
    text: string;
  }

  let { text }: Props = $props();

  let triggerEl = $state<HTMLButtonElement | null>(null);
  let open = $state(false);
  let coords = $state<{ left: number; top: number; below: boolean }>({
    left: 0,
    top: 0,
    below: false,
  });

  function updateCoords() {
    if (!triggerEl) return;
    const rect = triggerEl.getBoundingClientRect();
    const maxW = Math.min(256, window.innerWidth - 16);
    const left = Math.max(
      8,
      Math.min(rect.left + rect.width / 2 - maxW / 2, window.innerWidth - maxW - 8),
    );
    const below = rect.top < 110;
    coords = {
      left,
      top: below ? rect.bottom + 6 : rect.top - 6,
      below,
    };
  }

  function show() {
    updateCoords();
    open = true;
  }

  function hide() {
    open = false;
  }

  function toggle(e: MouseEvent) {
    e.stopPropagation();
    if (open) {
      open = false;
    } else {
      show();
    }
  }

  $effect(() => {
    if (!open) return;
    const onOutside = (e: MouseEvent) => {
      if (triggerEl && !triggerEl.contains(e.target as Node)) {
        open = false;
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") open = false;
    };
    const onScroll = () => {
      open = false;
    };
    document.addEventListener("click", onOutside);
    document.addEventListener("keydown", onKey);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onScroll);
    return () => {
      document.removeEventListener("click", onOutside);
      document.removeEventListener("keydown", onKey);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onScroll);
    };
  });
</script>

{#if accessibility.showInfoTips}
  <span class="inline-flex items-center ml-1">
    <button
      bind:this={triggerEl}
      type="button"
      class="w-3.5 h-3.5 rounded-full text-neutral-500/70 hover:text-neutral-200 focus-visible:text-neutral-200 transition-colors inline-flex items-center justify-center text-[10px] leading-none font-medium cursor-help"
      aria-label={text}
      aria-expanded={open}
      tabindex={0}
      onmouseenter={show}
      onmouseleave={hide}
      onfocus={show}
      onblur={hide}
      onclick={toggle}
    >?</button>
  </span>
{/if}

{#if open && accessibility.showInfoTips}
  <div
    use:portal
    role="tooltip"
    class="pointer-events-none fixed z-[95] w-64 max-w-[calc(100vw-16px)] rounded-lg border border-neutral-700 bg-neutral-900 px-2.5 py-2 text-xs leading-snug text-neutral-200 shadow-xl"
    style="left: {coords.left}px; top: {coords.top}px; {coords.below ? '' : 'transform: translateY(-100%);'}"
  >
    {text}
  </div>
{/if}
