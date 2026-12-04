<script lang="ts">
  import { generation } from "../../stores/generation.svelte.js";
  import { music } from "../../stores/music.svelte.js";
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { COMFY_CREDITS_URL, formatUsd } from "../../utils/openrouterUi.js";

  const usingComfyImage = $derived(generation.isComfyPartner);
  const usingComfyVideo = $derived(generation.mode === "video" && generation.videoUseComfyCloud);
  const usingComfyMusic = $derived(music.isComfyPartner);
  const usingComfyLlm = $derived(
    Boolean(promptAssistant.provider?.enabled && promptAssistant.provider?.provider === "comfy"),
  );
  const usingAnyComfyService = $derived(
    usingComfyImage || usingComfyVideo || usingComfyMusic || usingComfyLlm,
  );
  const show = $derived(
    usingAnyComfyService &&
      (comfyCredits.configured || comfyCredits.eligible || comfyCredits.loading),
  );

  $effect(() => {
    if (usingAnyComfyService) {
      void comfyCredits.ensureLoaded();
    }
  });

  const balanceText = $derived.by(() => {
    if (comfyCredits.status && !comfyCredits.status.error) {
      return formatUsd(comfyCredits.status.effective_balance_usd ?? 0);
    }
    return "--";
  });

  const warningText = $derived.by(() => {
    if (comfyCredits.status?.error) return comfyCredits.status.error;
    if (comfyCredits.checked && !comfyCredits.eligible) {
      return locale.t("settings.cloud.comfy_not_eligible");
    }
    return null;
  });

  const lowBalance = $derived(
    Boolean(comfyCredits.status && !comfyCredits.status.error && comfyCredits.status.effective_balance_usd < 0.5),
  );
</script>

{#if show}
  <div class="mb-2 flex items-center gap-2 text-xs">
    <span class="text-neutral-400">{locale.t("generation.comfy_credits.label")}</span>
    <span
      class="font-mono {comfyCredits.status?.error
        ? 'text-neutral-500'
        : !comfyCredits.eligible || lowBalance
          ? 'text-amber-300'
          : 'text-emerald-300'}"
    >
      {balanceText}
    </span>
    {#if warningText}
      <span
        class="flex shrink-0 text-amber-400"
        title={warningText}
        aria-label={warningText}
        role="img"
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/>
          <line x1="12" y1="9" x2="12" y2="13"/>
          <line x1="12" y1="17" x2="12.01" y2="17"/>
        </svg>
      </span>
    {/if}
    <a
      href={COMFY_CREDITS_URL}
      target="_blank"
      rel="noopener noreferrer"
      class="text-[11px] text-indigo-300 underline hover:text-indigo-200"
    >
      {locale.t("generation.comfy_credits.top_up")}
    </a>
    <button
      type="button"
      class="ml-auto rounded p-1 text-neutral-500 transition-colors hover:bg-neutral-800 hover:text-neutral-200 disabled:cursor-not-allowed disabled:opacity-40 cursor-pointer"
      disabled={comfyCredits.loading}
      title={locale.t("generation.comfy_credits.refresh")}
      aria-label={locale.t("generation.comfy_credits.refresh")}
      onclick={() => { void comfyCredits.refresh(); }}
    >
      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5 {comfyCredits.loading ? 'animate-spin' : ''}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <polyline points="23 4 23 10 17 10"/>
        <polyline points="1 20 1 14 7 14"/>
        <path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/>
      </svg>
    </button>
  </div>
{/if}
