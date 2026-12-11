<script lang="ts">
  import { model3d } from "../../stores/model3d.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import type { ExtensionPickerRequest } from "../../utils/extensionBridge.js";
  import { sourceHostLabel, type ExtensionImageTarget } from "../../utils/extensionBridgeLogic.js";
  import { portal } from "../../utils/portal.js";

  interface Props {
    request: ExtensionPickerRequest | null;
    busy?: boolean;
    onpick: (target: ExtensionImageTarget) => void;
    onclose: () => void;
  }

  let { request, busy = false, onpick, onclose }: Props = $props();

  const BASE_DESTINATIONS: ReadonlyArray<{ target: ExtensionImageTarget; labelKey: string }> = [
    { target: "metadata", labelKey: "extension_import.target_metadata" },
    { target: "img2img", labelKey: "extension_import.target_img2img" },
    { target: "edit", labelKey: "extension_import.target_edit" },
    { target: "inpaint", labelKey: "extension_import.target_inpaint" },
    { target: "outpaint", labelKey: "extension_import.target_outpaint" },
    { target: "controlnet", labelKey: "extension_import.target_controlnet" },
    { target: "reference", labelKey: "extension_import.target_reference" },
    { target: "style", labelKey: "extension_import.target_style" },
    { target: "character", labelKey: "extension_import.target_character" },
    { target: "video_first_frame", labelKey: "extension_import.target_video_first_frame" },
    { target: "video_last_frame", labelKey: "extension_import.target_video_last_frame" },
    { target: "video_reference", labelKey: "extension_import.target_video_reference" },
    { target: "tagger", labelKey: "extension_import.target_tagger" },
    { target: "editor", labelKey: "extension_import.target_editor" },
    { target: "comic", labelKey: "extension_import.target_comic" },
  ];

  const destinations = $derived(
    model3d.enabled
      ? [...BASE_DESTINATIONS, { target: "model3d" as const, labelKey: "extension_import.target_model3d" }]
      : BASE_DESTINATIONS,
  );

  const hostLabel = $derived(sourceHostLabel(request?.sourceUrl));
</script>

{#if request}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-[210] flex items-center justify-center bg-black/70 p-4"
    role="dialog"
    aria-modal="true"
    aria-labelledby="extension-import-title"
    tabindex="-1"
    onclick={(e) => { if (e.target === e.currentTarget && !busy) onclose(); }}
    onkeydown={(e) => { if (e.key === "Escape" && !busy) onclose(); }}
  >
    <div class="w-full max-w-lg rounded-xl border border-neutral-700 bg-neutral-900 shadow-2xl overflow-hidden">
      <div class="flex items-center justify-between border-b border-neutral-800 px-5 py-3.5">
        <h2 id="extension-import-title" class="text-sm font-semibold text-neutral-100">
          {locale.t("extension_import.title")}
        </h2>
        <button
          type="button"
          class="rounded-md px-2 py-1 text-xs text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200 disabled:opacity-50"
          disabled={busy}
          onclick={onclose}
        >
          {locale.t("common.cancel")}
        </button>
      </div>

      <div class="p-5 space-y-4">
        <div class="flex items-center gap-3.5 rounded-lg border border-neutral-800 bg-neutral-950/70 p-3">
          <img
            src={request.previewUrl}
            alt={request.filename}
            class="h-20 w-20 shrink-0 rounded-md object-contain bg-neutral-900 border border-neutral-800"
          />
          <div class="min-w-0 flex-1 space-y-1">
            <p class="truncate text-xs font-medium text-neutral-200">{request.filename}</p>
            {#if hostLabel}
              <p class="truncate text-[11px] text-neutral-400">
                {locale.t("extension_import.from_host", { host: hostLabel })}
              </p>
            {/if}
            {#if request.hasMetadata}
              <span class="inline-flex items-center rounded-full bg-indigo-500/20 border border-indigo-400/30 px-2 py-0.5 text-[10px] font-medium text-indigo-300">
                {locale.t("extension_import.metadata_detected")}
              </span>
            {/if}
          </div>
        </div>

        <div class="grid grid-cols-2 sm:grid-cols-3 gap-2">
          {#each destinations as item (item.target)}
            <button
              type="button"
              class="rounded-lg border border-neutral-700/80 bg-neutral-800/80 px-3 py-2 text-left text-xs font-medium text-neutral-100 hover:border-indigo-500 hover:bg-neutral-700/90 hover:text-neutral-50 transition-colors disabled:opacity-50"
              disabled={busy}
              onclick={() => onpick(item.target)}
            >
              {locale.t(item.labelKey)}
            </button>
          {/each}
        </div>
      </div>
    </div>
  </div>
{/if}
