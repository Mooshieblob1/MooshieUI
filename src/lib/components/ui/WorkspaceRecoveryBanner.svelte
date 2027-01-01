<script lang="ts">
  import { bgRemoval } from "../../stores/bgRemoval.svelte.js";
  import { canvas } from "../../stores/canvas.svelte.js";
  import { depthMap } from "../../stores/depthMap.svelte.js";
  import { imageEditor } from "../../stores/imageEditor.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { portal } from "../../utils/portal.js";
  import { formatRecoveryAge } from "../../utils/workspaceRecovery.js";

  let { onRestoreCanvas }: { onRestoreCanvas: () => void } = $props();

  const editorDraft = $derived(imageEditor.recoverableDraft);
  const canvasDraft = $derived(!canvas.isCanvasMode ? canvas.recoverableDraft : null);
  const blockedByOtherBanner = $derived(
    Boolean(imageEditor.source) ||
      bgRemoval.busy ||
      bgRemoval.needsModelPrompt ||
      Boolean(bgRemoval.error) ||
      depthMap.active,
  );
  const visible = $derived(!blockedByOtherBanner && (editorDraft !== null || canvasDraft !== null));

  function formatAge(savedAt: number): string {
    const age = formatRecoveryAge(savedAt);
    if (age.unit === "just_now") return locale.t("recovery.age_just_now");
    return locale.t(`recovery.age_${age.unit}`, { count: String(age.count) });
  }
</script>

{#if visible}
  <div
    use:portal
    role="status"
    class="fixed bottom-5 left-1/2 -translate-x-1/2 z-[240] rounded-xl border border-neutral-700 bg-neutral-900/95 px-3.5 py-2 text-xs text-neutral-100 shadow-2xl max-w-lg w-[calc(100vw-2rem)] sm:w-auto"
  >
    <ul class="divide-y divide-neutral-800">
      {#if editorDraft}
        <li class="flex items-center justify-between gap-3 py-1 first:pt-0 last:pb-0">
          <span class="text-neutral-200 truncate tabular-nums">
            {locale.t("recovery.editor_found", {
              name: editorDraft.name,
              age: formatAge(editorDraft.savedAt),
            })}
          </span>
          <div class="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              class="rounded-md bg-indigo-600 px-2.5 py-1 font-medium text-white hover:bg-indigo-500 transition-colors"
              onclick={() => imageEditor.openRecovered()}
            >
              {locale.t("recovery.restore")}
            </button>
            <button
              type="button"
              class="rounded-md px-2 py-1 text-neutral-400 hover:text-neutral-200 transition-colors"
              onclick={() => void imageEditor.dismissRecoverableDraft()}
            >
              {locale.t("recovery.dismiss")}
            </button>
          </div>
        </li>
      {/if}
      {#if canvasDraft}
        <li class="flex items-center justify-between gap-3 py-1 first:pt-0 last:pb-0">
          <span class="text-neutral-200 truncate tabular-nums">
            {locale.t("recovery.canvas_found", {
              age: formatAge(canvasDraft.savedAt),
              dims: `${canvasDraft.canvasWidth}x${canvasDraft.canvasHeight}`,
            })}
          </span>
          <div class="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              class="rounded-md bg-indigo-600 px-2.5 py-1 font-medium text-white hover:bg-indigo-500 transition-colors"
              onclick={() => onRestoreCanvas()}
            >
              {locale.t("recovery.restore")}
            </button>
            <button
              type="button"
              class="rounded-md px-2 py-1 text-neutral-400 hover:text-neutral-200 transition-colors"
              onclick={() => void canvas.dismissRecoverableDraft()}
            >
              {locale.t("recovery.dismiss")}
            </button>
          </div>
        </li>
      {/if}
    </ul>
  </div>
{/if}
