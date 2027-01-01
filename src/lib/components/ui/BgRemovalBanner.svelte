<script lang="ts">
  import { bgRemoval } from "../../stores/bgRemoval.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { portal } from "../../utils/portal.js";
  import Spinner from "./Spinner.svelte";
</script>

{#if bgRemoval.running || bgRemoval.downloading || bgRemoval.needsModelPrompt || bgRemoval.error}
  <div
    use:portal
    role="status"
    class="fixed bottom-5 left-1/2 -translate-x-1/2 z-[250] flex items-center gap-3 rounded-xl border border-neutral-700 bg-neutral-900/95 px-3.5 py-2.5 text-xs text-neutral-100 shadow-2xl max-w-md w-[calc(100vw-2rem)] sm:w-auto"
  >
    {#if bgRemoval.downloading}
      {@const pct = Math.round(bgRemoval.downloadProgress?.percent ?? 0)}
      <Spinner size="h-4 w-4" class="text-indigo-400 shrink-0" />
      <div class="min-w-44 flex-1 space-y-1">
        <div class="flex items-center justify-between gap-3 tabular-nums">
          <span class="text-neutral-200">{locale.t("bg_removal.downloading_birefnet")}</span>
          <span class="text-neutral-400">{pct}%</span>
        </div>
        <div class="h-1.5 w-full overflow-hidden rounded-full bg-neutral-800">
          <div
            class="h-full bg-indigo-500 transition-all"
            style="width: {Math.min(100, Math.max(0, bgRemoval.downloadProgress?.percent ?? 0)).toFixed(1)}%;"
          ></div>
        </div>
      </div>
    {:else if bgRemoval.running}
      <Spinner size="h-4 w-4" class="text-indigo-400 shrink-0" />
      <span class="text-neutral-200">{locale.t("bg_removal.running")}</span>
    {:else if bgRemoval.needsModelPrompt}
      <span class="text-neutral-200">{locale.t("bg_removal.missing_model")}</span>
      <div class="flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          class="rounded-md bg-indigo-600 px-2.5 py-1 font-medium text-white hover:bg-indigo-500 transition-colors"
          onclick={() => void bgRemoval.downloadModelAndResume()}
        >
          {locale.t("bg_removal.download_birefnet")}
        </button>
        <button
          type="button"
          class="rounded-md px-2 py-1 text-neutral-400 hover:text-neutral-200 transition-colors"
          onclick={() => bgRemoval.dismissPrompt()}
        >
          {locale.t("common.cancel")}
        </button>
      </div>
    {:else if bgRemoval.error}
      <span class="text-red-300 flex-1">{bgRemoval.error}</span>
      <button
        type="button"
        class="shrink-0 rounded-md px-2 py-1 text-neutral-400 hover:text-neutral-200 transition-colors"
        onclick={() => bgRemoval.dismissPrompt()}
      >
        {locale.t("common.close")}
      </button>
    {/if}
  </div>
{/if}
