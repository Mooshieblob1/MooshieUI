<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { portal } from "../../utils/portal.js";
  import { gallery, isVideoImage } from "../../stores/gallery.svelte.js";
  import { lazyThumbnail } from "../../utils/lazyThumbnail.js";
  import { locale } from "../../stores/locale.svelte.js";
  import type { OutputImage } from "../../types/index.js";

  interface Props {
    onAdd: (images: OutputImage[]) => void;
    onclose: () => void;
  }

  let { onAdd, onclose }: Props = $props();

  const selectedKeys = new SvelteSet<string>();
  let renderLimit = $state(60);

  const eligibleImages = $derived(
    gallery.images.filter((img) => !isVideoImage(img)).slice(0, renderLimit),
  );

  function keyFor(img: OutputImage): string {
    return img.gallery_filename ?? `${img.prompt_id}::${img.filename}`;
  }

  function toggle(img: OutputImage) {
    const k = keyFor(img);
    if (selectedKeys.has(k)) selectedKeys.delete(k);
    else selectedKeys.add(k);
  }

  function submit() {
    const picked = gallery.images.filter((img) => selectedKeys.has(keyFor(img)));
    if (picked.length > 0) onAdd(picked);
    onclose();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4"
  onclick={(e) => { if (e.target === e.currentTarget) onclose(); }}
>
  <div
    role="dialog"
    aria-modal="true"
    aria-label={locale.t("tagger.pick_from_gallery")}
    class="flex max-h-[82vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-neutral-700 bg-neutral-900 shadow-2xl"
  >
    <div class="flex items-center justify-between gap-3 border-b border-neutral-800 px-5 py-3">
      <h2 class="text-sm font-semibold text-neutral-100">{locale.t("tagger.pick_from_gallery")}</h2>
      <div class="flex items-center gap-2">
        <span class="text-xs text-neutral-400">
          {locale.t("tagger.selected_count", { count: String(selectedKeys.size) })}
        </span>
        <button
          type="button"
          onclick={onclose}
          aria-label={locale.t("common.close")}
          class="rounded-lg p-1 text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200 cursor-pointer"
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
        </button>
      </div>
    </div>

    <div class="flex-1 overflow-y-auto p-4">
      {#if eligibleImages.length === 0}
        <p class="py-12 text-center text-sm text-neutral-500">{locale.t("tagger.gallery_empty")}</p>
      {:else}
        <div class="grid grid-cols-3 sm:grid-cols-4 md:grid-cols-5 gap-2">
          {#each eligibleImages as image (keyFor(image))}
            {@const checked = selectedKeys.has(keyFor(image))}
            <button
              type="button"
              onclick={() => toggle(image)}
              class="group relative aspect-square overflow-hidden rounded-xl border-2 transition-all cursor-pointer {checked
                ? 'border-indigo-500 ring-2 ring-indigo-500/40'
                : 'border-neutral-800 hover:border-neutral-600'}"
            >
              <img
                use:lazyThumbnail={{ image, size: 220 }}
                alt={image.filename}
                class="h-full w-full object-cover"
              />
              <span
                class="absolute top-1.5 right-1.5 flex h-5 w-5 items-center justify-center rounded-full border text-[11px] font-bold {checked
                  ? 'border-indigo-400 bg-indigo-600 text-white'
                  : 'border-white/50 bg-black/50 text-transparent group-hover:text-white/70'}"
              >✓</span>
            </button>
          {/each}
        </div>
        {#if gallery.images.length > renderLimit}
          <div class="mt-3 flex justify-center">
            <button
              type="button"
              onclick={() => { renderLimit += 60; }}
              class="rounded-lg border border-neutral-700 px-3 py-1.5 text-xs text-neutral-300 hover:bg-neutral-800 cursor-pointer"
            >{locale.t("tagger.load_more_gallery")}</button>
          </div>
        {/if}
      {/if}
    </div>

    <div class="flex items-center justify-end gap-2 border-t border-neutral-800 px-5 py-3">
      <button
        type="button"
        onclick={onclose}
        class="rounded-lg bg-neutral-800 px-3 py-1.5 text-xs text-neutral-300 hover:bg-neutral-700 cursor-pointer"
      >{locale.t("common.cancel")}</button>
      <button
        type="button"
        onclick={submit}
        disabled={selectedKeys.size === 0}
        class="rounded-lg bg-indigo-600 px-4 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40 cursor-pointer"
      >{locale.t("tagger.add_selected", { count: String(selectedKeys.size) })}</button>
    </div>
  </div>
</div>
