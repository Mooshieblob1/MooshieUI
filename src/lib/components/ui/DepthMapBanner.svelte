<script lang="ts">
  import { bgRemoval } from "../../stores/bgRemoval.svelte.js";
  import { depthMap } from "../../stores/depthMap.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { portal } from "../../utils/portal.js";
  import Spinner from "./Spinner.svelte";

  let { userRole = "admin" }: { userRole?: string } = $props();
  const canInstall = $derived(userRole === "admin" || userRole === "moderator");
  const bgBannerVisible = $derived(
    bgRemoval.running || bgRemoval.downloading || bgRemoval.needsModelPrompt || Boolean(bgRemoval.error),
  );
</script>

{#if depthMap.active && !bgBannerVisible}
  <div
    use:portal
    role="status"
    class="fixed bottom-5 left-1/2 -translate-x-1/2 z-[250] flex items-center gap-3 rounded-xl border border-neutral-700 bg-neutral-900/95 px-3.5 py-2.5 text-xs text-neutral-100 shadow-2xl max-w-md w-[calc(100vw-2rem)] sm:w-auto"
  >
    {#if depthMap.installing}
      <Spinner size="h-4 w-4" class="text-indigo-400 shrink-0" />
      <span class="text-neutral-200">{locale.t("depth_map.installing")}</span>
    {:else if depthMap.running}
      <Spinner size="h-4 w-4" class="text-indigo-400 shrink-0" />
      <span class="text-neutral-200">{locale.t("depth_map.running")}</span>
    {:else if depthMap.needsInstallPrompt}
      <span class="text-neutral-200">{locale.t("depth_map.missing_nodes")}</span>
      <div class="flex items-center gap-1.5 shrink-0">
        {#if canInstall}
          <button
            type="button"
            class="rounded-md bg-indigo-600 px-2.5 py-1 font-medium text-white hover:bg-indigo-500 transition-colors"
            onclick={() => void depthMap.installPreprocessorsAndResume()}
          >
            {locale.t("depth_map.install_preprocessors")}
          </button>
        {/if}
        <button
          type="button"
          class="rounded-md px-2 py-1 text-neutral-400 hover:text-neutral-200 transition-colors"
          onclick={() => depthMap.dismissPrompt()}
        >
          {locale.t("common.cancel")}
        </button>
      </div>
    {:else if depthMap.error}
      <span class="text-red-300 flex-1">{depthMap.error}</span>
      <button
        type="button"
        class="shrink-0 rounded-md px-2 py-1 text-neutral-400 hover:text-neutral-200 transition-colors"
        onclick={() => depthMap.dismissPrompt()}
      >
        {locale.t("common.close")}
      </button>
    {/if}
  </div>
{/if}
