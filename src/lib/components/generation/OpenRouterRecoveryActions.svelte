<script lang="ts">
  import { locale } from "../../stores/locale.svelte.js";
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import {
    COMFY_API_KEYS_URL,
    COMFY_CREDITS_URL,
    OPENROUTER_CREDITS_URL,
    type OpenRouterRecoveryKind,
  } from "../../utils/openrouterUi.js";

  interface Props {
    kind: OpenRouterRecoveryKind;
    onResolved?: () => void;
  }

  let { kind, onResolved }: Props = $props();
  let switchingLocal = $state(false);
  const isComfy = $derived(
    kind === "comfy_insufficient_credits" ||
      kind === "comfy_rate_limited" ||
      kind === "comfy_invalid_key",
  );

  async function switchToLocal() {
    if (promptAssistant.hasInstalledModel) {
      switchingLocal = true;
      try {
        await promptAssistant.setExternalEnabled(false);
        onResolved?.();
      } finally {
        switchingLocal = false;
      }
    } else {
      promptAssistant.openSetupModal("local", onResolved);
    }
  }
</script>

<div class="mt-2 flex flex-wrap gap-1.5">
  {#if isComfy}
    {#if kind === "comfy_invalid_key"}
      <a
        href={COMFY_API_KEYS_URL}
        target="_blank"
        rel="noopener noreferrer"
        class="rounded border border-indigo-500/60 bg-indigo-500/20 px-2 py-1 text-[11px] font-medium text-indigo-200 transition-colors hover:bg-indigo-500/30"
      >
        {locale.t("prompt_assistant.comfy_get_key")}
      </a>
    {:else}
      <a
        href={COMFY_CREDITS_URL}
        target="_blank"
        rel="noopener noreferrer"
        class="rounded border px-2 py-1 text-[11px] font-medium transition-colors {kind === 'comfy_insufficient_credits'
          ? 'border-indigo-500/60 bg-indigo-500/20 text-indigo-200 hover:bg-indigo-500/30'
          : 'border-neutral-600 bg-neutral-800/80 text-neutral-200 hover:bg-neutral-700'}"
      >
        {locale.t("prompt_assistant.comfy_buy_credits")}
      </a>
    {/if}
  {:else}
    <a
      href={OPENROUTER_CREDITS_URL}
      target="_blank"
      rel="noopener noreferrer"
      class="rounded border px-2 py-1 text-[11px] font-medium transition-colors {kind === 'insufficient_credits'
        ? 'border-indigo-500/60 bg-indigo-500/20 text-indigo-200 hover:bg-indigo-500/30'
        : 'border-neutral-600 bg-neutral-800/80 text-neutral-200 hover:bg-neutral-700'}"
    >
      {locale.t("prompt_assistant.openrouter_add_credits")}
    </a>
    <button
      type="button"
      onclick={() => promptAssistant.openSetupModal("openrouter", onResolved)}
      class="rounded border px-2 py-1 text-[11px] font-medium transition-colors {kind === 'rate_limited'
        ? 'border-indigo-500/60 bg-indigo-500/20 text-indigo-200 hover:bg-indigo-500/30'
        : 'border-neutral-600 bg-neutral-800/80 text-neutral-200 hover:bg-neutral-700'}"
    >
      {locale.t("prompt_assistant.openrouter_switch_preset")}
    </button>
  {/if}
  <button
    type="button"
    disabled={switchingLocal || promptAssistant.providerBusy}
    onclick={() => void switchToLocal()}
    class="rounded border border-neutral-600 bg-neutral-800/80 px-2 py-1 text-[11px] font-medium text-neutral-200 transition-colors hover:bg-neutral-700 disabled:opacity-50"
  >
    {locale.t("prompt_assistant.openrouter_switch_local")}
  </button>
</div>
