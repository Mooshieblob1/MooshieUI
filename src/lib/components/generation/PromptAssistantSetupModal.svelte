<script lang="ts">
  import { portal } from "../../utils/portal.js";
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { isBrowserMode } from "../../utils/ipc.js";
  import { cancelLlmOauth } from "../../utils/api.js";
  import type { LlmVariant, OpenRouterPresetId } from "../../types/index.js";
  import { llmFit } from "../../utils/llmFit.js";
  import {
    OPENROUTER_CREDITS_URL,
    formatUsd,
    resolveActiveOpenRouterPreset,
    safeXaiUrl,
  } from "../../utils/openrouterUi.js";

  type SetupStep = "choose" | "subscription" | "openrouter" | "local";

  let {
    onClose,
    onInstalled,
    onOpenSettings,
  }: {
    onClose: () => void;
    onInstalled?: () => void;
    onOpenSettings?: () => void;
  } = $props();

  let step = $state<SetupStep>(promptAssistant.setupModalStep);
  let error = $state<string | null>(null);

  // OpenRouter flow state
  let selectedPreset = $state<OpenRouterPresetId>("balanced");
  let showManualKey = $state(false);
  let manualKeyInput = $state("");
  let showComfyKey = $state(false);
  let comfyKeyInput = $state("");

  // Local GGUF flow state
  const hw = $derived(promptAssistant.hardware);
  // A captioner only describes images; Interrogate offers it, not this setup.
  const catalog = $derived(promptAssistant.catalog.filter((e) => e.purpose !== "captioner"));

  let selectedId = $state(promptAssistant.selectedModelId ?? "");
  let selectedVariant = $state("");

  const provider = $derived(promptAssistant.provider);
  const manifest = $derived(promptAssistant.presets);
  const openrouterStatus = $derived(promptAssistant.openrouterStatus);
  const isOpenRouterConnected = $derived(
    provider?.provider === "openrouter" && !!provider?.api_key_configured,
  );
  const deviceCodeHref = $derived(
    safeXaiUrl(promptAssistant.deviceCode?.verification_uri_complete) ??
      safeXaiUrl(promptAssistant.deviceCode?.verification_uri),
  );
  const presetIds: readonly OpenRouterPresetId[] = ["free", "balanced", "quality"];
  const busy = $derived(promptAssistant.providerBusy || promptAssistant.isDownloading);

  $effect(() => {
    if (!selectedId && promptAssistant.selectedModelId) {
      selectedId = promptAssistant.selectedModelId;
    }
    if (selectedId && !selectedVariant) {
      selectedVariant = promptAssistant.defaultVariantKey(selectedId);
    }
  });

  $effect(() => {
    if (step !== "openrouter") return;
    void promptAssistant.loadPresets();
    if (
      isOpenRouterConnected &&
      !promptAssistant.openrouterStatus &&
      !promptAssistant.openrouterStatusLoading &&
      !promptAssistant.openrouterStatusError
    ) {
      void promptAssistant.refreshOpenRouterStatus();
    }
  });

  function syncDefaultPreset() {
    const active = resolveActiveOpenRouterPreset(provider, manifest);
    if (active === "free" || active === "balanced" || active === "quality") {
      selectedPreset = active;
    } else if (openrouterStatus?.is_free_tier) {
      selectedPreset = "free";
    } else {
      selectedPreset = "balanced";
    }
  }

  $effect(() => {
    if (step === "openrouter" && isOpenRouterConnected) {
      const active = resolveActiveOpenRouterPreset(provider, manifest);
      if (active === "free" || active === "balanced" || active === "quality") {
        selectedPreset = active;
      } else if (openrouterStatus?.is_free_tier) {
        selectedPreset = "free";
      }
    }
  });

  function openStep(next: SetupStep) {
    error = null;
    step = next;
    if (next === "openrouter") {
      void promptAssistant.loadPresets();
      syncDefaultPreset();
    }
  }

  async function connectSubscription(id: "chatgpt" | "xai-oauth" | "gemini-cli") {
    error = null;
    try {
      await promptAssistant.connectOauth(id);
      onInstalled?.();
      onClose();
    } catch (e: unknown) {
      error = String(e);
    }
  }

  async function connectOpenRouterOauth() {
    error = null;
    try {
      await promptAssistant.connectOauth("openrouter");
      await promptAssistant.loadPresets();
      syncDefaultPreset();
    } catch (e: unknown) {
      error = String(e);
    }
  }

  async function connectOpenRouterWithKey() {
    const key = manualKeyInput.trim();
    if (!key) return;
    error = null;
    try {
      if (provider?.provider !== "openrouter") {
        await promptAssistant.selectProvider("openrouter");
      }
      await promptAssistant.saveApiKey(key);
      manualKeyInput = "";
      showManualKey = false;
      await promptAssistant.loadPresets();
      syncDefaultPreset();
    } catch (e: unknown) {
      error = String(e);
    }
  }

  async function connectComfyWithKey() {
    const key = comfyKeyInput.trim();
    if (!key) return;
    error = null;
    try {
      if (provider?.provider !== "comfy") {
        await promptAssistant.selectProvider("comfy");
      }
      await promptAssistant.saveApiKey(key);
      await promptAssistant.setExternalEnabled(true);
      await promptAssistant.refreshStatus();
      comfyKeyInput = "";
      showComfyKey = false;
      onInstalled?.();
      onClose();
    } catch (e: unknown) {
      error = String(e);
    }
  }

  async function confirmOpenRouterPreset() {
    error = null;
    try {
      await promptAssistant.applyOpenRouterPreset(selectedPreset);
      onInstalled?.();
      onClose();
    } catch (e: unknown) {
      error = String(e);
    }
  }

  function variantKey(v: LlmVariant): string {
    return `gguf:${v.quant}`;
  }

  function variantLabel(v: LlmVariant): string {
    return `GGUF ${v.quant}`;
  }

  function fits(v: LlmVariant): boolean {
    return llmFit(v, hw) !== null;
  }

  /** Why a variant is greyed out. */
  function needsLabel(v: LlmVariant): string {
    const gb = (mb: number) => (mb / 1024).toFixed(1);
    return v.cpu_moe_vram_mb != null
      ? locale.t("prompt_assistant.needs_vram_or_ram", {
          gb: gb(v.vram_mb),
          moe: gb(v.cpu_moe_vram_mb + 1500),
          ram: String(Math.ceil(v.size_mb / 1024 / 0.7)),
        })
      : locale.t("prompt_assistant.needs_vram", { gb: gb(v.vram_mb) });
  }

  function isInstalled(id: string): boolean {
    return promptAssistant.status?.installed_models.includes(id) ?? false;
  }

  async function downloadLocal() {
    if (!selectedId || !selectedVariant) return;
    error = null;
    try {
      promptAssistant.selectedModelId = selectedId;
      await promptAssistant.download(selectedId, selectedVariant);
      if (promptAssistant.provider?.enabled) {
        await promptAssistant.setExternalEnabled(false);
      }
      onInstalled?.();
      onClose();
    } catch (e: unknown) {
      error = String(e);
    }
  }

  function hardwareLabel(): string {
    if (!hw) return locale.t("prompt_assistant.detecting_hardware");
    if (hw.gpus.length === 0) {
      return locale.t("prompt_assistant.cpu_only");
    }
    const g = hw.gpus[0];
    const vramGb = (g.vram_mb / 1024).toFixed(0);
    return `${g.name} — ${vramGb} GB VRAM`;
  }

  function modalTitle(): string {
    switch (step) {
      case "subscription":
        return locale.t("prompt_assistant.path_subscription_title");
      case "openrouter":
        return locale.t("prompt_assistant.path_openrouter_title");
      case "local":
        return locale.t("prompt_assistant.path_local_title");
      default:
        return locale.t("prompt_assistant.easy_setup_title");
    }
  }

  function openrouterStatusBadge(): string {
    if (promptAssistant.openrouterStatusLoading) {
      return locale.t("prompt_assistant.openrouter_checking_status");
    }
    if (!openrouterStatus) {
      return locale.t("prompt_assistant.openrouter_status_connected");
    }
    if (openrouterStatus.is_free_tier) {
      return locale.t("prompt_assistant.openrouter_status_free");
    }
    if (openrouterStatus.limit_remaining != null) {
      return locale.t("prompt_assistant.openrouter_status_remaining", {
        amount: formatUsd(openrouterStatus.limit_remaining),
      });
    }
    if (openrouterStatus.usage > 0) {
      return locale.t("prompt_assistant.openrouter_status_used", {
        amount: formatUsd(openrouterStatus.usage),
      });
    }
    return locale.t("prompt_assistant.openrouter_status_connected");
  }

  function isSubConnected(id: string): boolean {
    if (provider?.provider !== id) return false;
    return id === "xai-oauth" ? !!provider.api_key_configured : !!provider.signed_in;
  }
</script>

<div
  use:portal
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4"
  onclick={() => { if (!busy) onClose(); }}
  role="presentation"
>
  <div
    class="max-h-[85vh] w-full max-w-2xl overflow-y-auto rounded-xl border border-neutral-700 bg-neutral-900 p-5 shadow-2xl"
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => { if (e.key === "Escape" && !busy) onClose(); }}
    tabindex="-1"
    role="dialog"
    aria-modal="true"
  >
    <div class="mb-4 flex items-center justify-between gap-2">
      <div class="flex items-center gap-2 min-w-0">
        {#if step !== "choose"}
          <button
            type="button"
            disabled={busy}
            onclick={() => openStep("choose")}
            class="touch-target rounded-lg border border-neutral-700 px-2.5 py-1 text-xs text-neutral-300 hover:bg-neutral-800 disabled:opacity-40"
            aria-label={locale.t("common.back")}
          >
            ←
          </button>
        {/if}
        <h2 class="text-lg font-semibold text-neutral-100 truncate">
          {modalTitle()}
        </h2>
      </div>
      <button
        type="button"
        disabled={busy}
        class="rounded-lg px-2 py-1 text-neutral-400 hover:bg-neutral-800 disabled:opacity-40"
        onclick={onClose}
        aria-label={locale.t("common.close")}
      >
        ✕
      </button>
    </div>

    {#if error}
      <div class="mb-3 rounded-lg border border-red-700 bg-red-900/30 px-3 py-2 text-sm text-red-300 break-words">
        {error}
      </div>
    {/if}

    {#if step === "choose"}
      <div class="space-y-3">
        <!-- Path 1: Existing subscription -->
        <button
          type="button"
          onclick={() => openStep("subscription")}
          class="w-full rounded-xl border border-neutral-700 bg-neutral-800/40 p-4 text-left transition-colors hover:border-indigo-500/70 hover:bg-neutral-800"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="font-medium text-neutral-100">
              {locale.t("prompt_assistant.path_subscription_title")}
            </span>
            <span class="rounded bg-emerald-500/15 border border-emerald-500/30 px-2 py-0.5 text-[10px] font-medium text-emerald-300">
              {locale.t("prompt_assistant.badge_no_extra_cost")}
            </span>
          </div>
          <p class="mt-1 text-xs text-neutral-400">
            {locale.t("prompt_assistant.path_subscription_desc")}
          </p>
        </button>

        <!-- Path 2: Easy Cloud AI (OpenRouter) -->
        <button
          type="button"
          onclick={() => openStep("openrouter")}
          class="w-full rounded-xl border border-indigo-500/50 bg-indigo-950/20 p-4 text-left transition-colors hover:border-indigo-400 hover:bg-indigo-950/35"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="font-medium text-neutral-100">
              {locale.t("prompt_assistant.path_openrouter_title")}
            </span>
            <div class="flex items-center gap-1.5">
              <span class="rounded bg-indigo-500/20 border border-indigo-500/40 px-2 py-0.5 text-[10px] font-medium text-indigo-200">
                {locale.t("prompt_assistant.badge_recommended")}
              </span>
              <span class="rounded bg-neutral-800 border border-neutral-700 px-2 py-0.5 text-[10px] text-neutral-300">
                {locale.t("prompt_assistant.badge_free_tier")}
              </span>
            </div>
          </div>
          <p class="mt-1 text-xs text-neutral-400">
            {locale.t("prompt_assistant.path_openrouter_desc")}
          </p>
        </button>

        <!-- Path 3: Local GGUF -->
        <button
          type="button"
          onclick={() => openStep("local")}
          class="w-full rounded-xl border border-neutral-700 bg-neutral-800/40 p-4 text-left transition-colors hover:border-neutral-500 hover:bg-neutral-800"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="font-medium text-neutral-100">
              {locale.t("prompt_assistant.path_local_title")}
            </span>
            <span class="rounded bg-neutral-800 border border-neutral-700 px-2 py-0.5 text-[10px] text-neutral-300">
              {locale.t("prompt_assistant.badge_offline")}
            </span>
          </div>
          <p class="mt-1 text-xs text-neutral-400">
            {locale.t("prompt_assistant.path_local_desc")}
          </p>
        </button>
      </div>

      {#if onOpenSettings}
        <div class="mt-4 flex justify-end border-t border-neutral-800 pt-3">
          <button
            type="button"
            onclick={onOpenSettings}
            class="text-xs text-neutral-400 underline hover:text-neutral-200"
          >
            {locale.t("prompt_assistant.advanced_settings")}
          </button>
        </div>
      {/if}

    {:else if step === "subscription"}
      <div class="mb-3 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-200">
        {locale.t("prompt_assistant.subscription_extra_note")}
      </div>

      <div class="space-y-2.5">
        <!-- ChatGPT -->
        <div class="rounded-xl border border-neutral-700 bg-neutral-800/40 p-3.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div class="flex items-center gap-2">
                <span class="font-medium text-sm text-neutral-100">
                  {locale.t("settings.prompt_assistant.provider_chatgpt")}
                </span>
                {#if isSubConnected("chatgpt")}
                  <span class="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] text-emerald-300">
                    {locale.t("prompt_assistant.connected")}
                  </span>
                {/if}
              </div>
              <p class="mt-0.5 text-xs text-neutral-400">
                {locale.t("prompt_assistant.sub_chatgpt_note")}
              </p>
            </div>
            {#if isBrowserMode}
              <span class="rounded border border-neutral-700 bg-neutral-900 px-2.5 py-1 text-[11px] text-neutral-400">
                {locale.t("prompt_assistant.desktop_only_badge")}
              </span>
            {:else}
              <button
                type="button"
                disabled={busy}
                onclick={() => void connectSubscription("chatgpt")}
                class="touch-target rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
              >
                {promptAssistant.oauthBusy
                  ? locale.t("settings.prompt_assistant.companion_waiting")
                  : locale.t("settings.prompt_assistant.oauth_connect", {
                      provider: locale.t("settings.prompt_assistant.provider_chatgpt"),
                    })}
              </button>
            {/if}
          </div>
        </div>

        <!-- SuperGrok (xAI device grant: works in desktop AND browser mode) -->
        <div class="rounded-xl border border-neutral-700 bg-neutral-800/40 p-3.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div class="flex items-center gap-2">
                <span class="font-medium text-sm text-neutral-100">
                  {locale.t("prompt_assistant.sub_grok_title")}
                </span>
                {#if isSubConnected("xai-oauth")}
                  <span class="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] text-emerald-300">
                    {locale.t("prompt_assistant.connected")}
                  </span>
                {/if}
              </div>
              <p class="mt-0.5 text-xs text-neutral-400">
                {locale.t("prompt_assistant.sub_grok_note")}
              </p>
            </div>
            <button
              type="button"
              disabled={busy}
              onclick={() => void connectSubscription("xai-oauth")}
              class="touch-target rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
            >
              {promptAssistant.oauthBusy
                ? locale.t("settings.prompt_assistant.oauth_waiting")
                : locale.t("prompt_assistant.sub_grok_connect")}
            </button>
          </div>

          {#if promptAssistant.deviceCode}
            <div class="mt-3 rounded-lg border border-indigo-500/40 bg-indigo-500/5 px-3 py-2 space-y-1">
              <p class="text-[11px] text-neutral-300">
                {locale.t("settings.prompt_assistant.device_code_title")}
              </p>
              <p class="font-mono text-base tracking-widest text-indigo-200 select-all">
                {promptAssistant.deviceCode.user_code}
              </p>
              {#if deviceCodeHref}
                <a
                  href={deviceCodeHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-xs text-indigo-300 underline break-all"
                >
                  {promptAssistant.deviceCode.verification_uri}
                </a>
              {:else}
                <p class="text-xs text-neutral-400 break-all select-all">
                  {promptAssistant.deviceCode.verification_uri}
                </p>
              {/if}
            </div>
          {/if}
        </div>

        <!-- Google AI -->
        <div class="rounded-xl border border-neutral-700 bg-neutral-800/40 p-3.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div class="flex items-center gap-2">
                <span class="font-medium text-sm text-neutral-100">
                  {locale.t("prompt_assistant.sub_google_title")}
                </span>
                {#if isSubConnected("gemini-cli")}
                  <span class="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px] text-emerald-300">
                    {locale.t("prompt_assistant.connected")}
                  </span>
                {/if}
              </div>
              <p class="mt-0.5 text-xs text-neutral-400">
                {locale.t("prompt_assistant.sub_google_note")}
              </p>
            </div>
            {#if isBrowserMode}
              <span class="rounded border border-neutral-700 bg-neutral-900 px-2.5 py-1 text-[11px] text-neutral-400">
                {locale.t("prompt_assistant.desktop_only_badge")}
              </span>
            {:else}
              <button
                type="button"
                disabled={busy}
                onclick={() => void connectSubscription("gemini-cli")}
                class="touch-target rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
              >
                {promptAssistant.oauthBusy
                  ? locale.t("settings.prompt_assistant.companion_waiting")
                  : locale.t("prompt_assistant.sub_google_connect")}
              </button>
            {/if}
          </div>
        </div>
      </div>

      {#if promptAssistant.oauthBusy}
        <div class="mt-3 flex justify-end">
          <button
            type="button"
            onclick={() => { void cancelLlmOauth(); }}
            class="rounded-lg border border-neutral-700 px-3 py-1.5 text-xs text-neutral-300 hover:bg-neutral-800"
          >
            {locale.t("common.cancel")}
          </button>
        </div>
      {/if}

    {:else if step === "openrouter"}
      {#if !isOpenRouterConnected}
        <div class="space-y-4">
          {#if !isBrowserMode}
            <div class="rounded-xl border border-indigo-500/40 bg-indigo-950/20 p-4 space-y-3">
              <p class="text-xs text-neutral-300">
                {locale.t("prompt_assistant.openrouter_connect_desc")}
              </p>
              <button
                type="button"
                disabled={busy}
                onclick={() => void connectOpenRouterOauth()}
                class="touch-target w-full rounded-lg bg-indigo-600 px-4 py-2.5 text-sm font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
              >
                {promptAssistant.oauthBusy
                  ? locale.t("settings.prompt_assistant.oauth_waiting")
                  : locale.t("prompt_assistant.openrouter_connect_cta")}
              </button>
            </div>
          {:else}
            <div class="rounded-lg border border-neutral-700 bg-neutral-800/60 px-3 py-2 text-xs text-neutral-300">
              {locale.t("settings.prompt_assistant.oauth_desktop_only")}
            </div>
          {/if}

          {#if isBrowserMode || showManualKey}
            <div class="rounded-xl border border-neutral-700 bg-neutral-800/40 p-3.5 space-y-2">
              <label for="wizard-openrouter-key" class="block text-xs text-neutral-300">
                {locale.t("settings.prompt_assistant.external_key")}
              </label>
              <div class="flex flex-wrap gap-2">
                <input
                  id="wizard-openrouter-key"
                  type="password"
                  bind:value={manualKeyInput}
                  disabled={busy}
                  placeholder="sk-or-..."
                  autocomplete="off"
                  spellcheck="false"
                  class="flex-1 min-w-[180px] rounded-lg border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
                />
                <button
                  type="button"
                  disabled={busy || !manualKeyInput.trim()}
                  onclick={() => void connectOpenRouterWithKey()}
                  class="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                >
                  {locale.t("prompt_assistant.openrouter_connect_key")}
                </button>
              </div>
            </div>
          {:else}
            <div class="flex flex-wrap items-center gap-3">
              <button
                type="button"
                onclick={() => { showManualKey = true; showComfyKey = false; }}
                class="text-xs text-neutral-400 underline hover:text-neutral-200"
              >
                {locale.t("prompt_assistant.openrouter_paste_key_instead")}
              </button>
              <button
                type="button"
                onclick={() => { showComfyKey = !showComfyKey; }}
                class="text-xs text-neutral-400 underline hover:text-neutral-200"
              >
                {locale.t("prompt_assistant.comfy_use_instead")}
              </button>
            </div>
          {/if}

          {#if isBrowserMode && !showComfyKey}
            <button
              type="button"
              onclick={() => { showComfyKey = true; }}
              class="text-xs text-neutral-400 underline hover:text-neutral-200"
            >
              {locale.t("prompt_assistant.comfy_use_instead")}
            </button>
          {/if}

          {#if showComfyKey}
            <div class="rounded-xl border border-neutral-700 bg-neutral-800/40 p-3.5 space-y-2">
              <p class="text-xs text-neutral-300">
                {locale.t("prompt_assistant.comfy_connect_hint")}
              </p>
              <div class="flex flex-wrap items-center gap-2 text-xs">
                <a
                  href="https://platform.comfy.org/profile/api-keys"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-indigo-300 underline hover:text-indigo-200"
                >
                  {locale.t("prompt_assistant.comfy_get_key")}
                </a>
                <span class="text-neutral-600" aria-hidden="true">·</span>
                <a
                  href="https://platform.comfy.org/profile"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-indigo-300 underline hover:text-indigo-200"
                >
                  {locale.t("prompt_assistant.comfy_buy_credits")}
                </a>
              </div>
              <div class="flex flex-wrap gap-2">
                <input
                  id="wizard-comfy-key"
                  type="password"
                  bind:value={comfyKeyInput}
                  disabled={busy}
                  placeholder="ck_..."
                  autocomplete="off"
                  spellcheck="false"
                  class="flex-1 min-w-[180px] rounded-lg border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
                />
                <button
                  type="button"
                  disabled={busy || !comfyKeyInput.trim()}
                  onclick={() => void connectComfyWithKey()}
                  class="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
                >
                  {locale.t("prompt_assistant.comfy_connect_cta")}
                </button>
              </div>
            </div>
          {/if}
        </div>
      {:else}
        <div class="space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-3 py-2 text-xs text-emerald-200">
            <span>{openrouterStatusBadge()}</span>
            <button
              type="button"
              disabled={promptAssistant.openrouterStatusLoading}
              onclick={() => void promptAssistant.refreshOpenRouterStatus()}
              class="rounded border border-emerald-500/30 px-2 py-0.5 text-[11px] hover:bg-emerald-500/20 disabled:opacity-50"
            >
              {locale.t("common.refresh")}
            </button>
          </div>

          <div class="space-y-2">
            {#each presetIds as id (id)}
              {@const preset = manifest?.openrouter[id]}
              {@const selected = selectedPreset === id}
              <button
                type="button"
                title={preset?.primary_model ?? ""}
                onclick={() => { selectedPreset = id; }}
                class="w-full rounded-xl border p-3.5 text-left transition-colors {selected
                  ? 'border-indigo-500 bg-neutral-800'
                  : 'border-neutral-700 bg-neutral-800/30 hover:bg-neutral-800/60'}"
              >
                <div class="flex flex-wrap items-center justify-between gap-2">
                  <span class="font-medium text-sm text-neutral-100">
                    {locale.t(`prompt_assistant.preset_${id}_title`)}
                  </span>
                  <div class="flex flex-wrap gap-1">
                    {#if id === "free"}
                      <span class="rounded bg-emerald-500/15 border border-emerald-500/30 px-1.5 py-0.5 text-[10px] text-emerald-300">
                        {locale.t("prompt_assistant.preset_badge_free")}
                      </span>
                    {:else if id === "balanced"}
                      <span class="rounded bg-indigo-500/20 border border-indigo-500/40 px-1.5 py-0.5 text-[10px] text-indigo-200">
                        {locale.t("prompt_assistant.badge_recommended")}
                      </span>
                    {/if}
                    {#if preset?.supports_vision ?? true}
                      <span class="rounded bg-neutral-700/80 px-1.5 py-0.5 text-[10px] text-neutral-300">
                        {locale.t("prompt_assistant.preset_badge_vision")}
                      </span>
                    {/if}
                    {#if preset?.supports_reasoning ?? id !== "free"}
                      <span class="rounded bg-neutral-700/80 px-1.5 py-0.5 text-[10px] text-neutral-300">
                        {locale.t("prompt_assistant.preset_badge_reasoning")}
                      </span>
                    {/if}
                  </div>
                </div>
                <p class="mt-1 text-xs text-neutral-400">
                  {locale.t(`prompt_assistant.preset_${id}_desc`)}
                </p>
              </button>
            {/each}
          </div>

          {#if openrouterStatus?.is_free_tier && selectedPreset !== "free"}
            <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs text-amber-200">
              <span>{locale.t("prompt_assistant.openrouter_paid_preset_hint")}</span>
              <a
                href={OPENROUTER_CREDITS_URL}
                target="_blank"
                rel="noopener noreferrer"
                class="font-medium underline hover:text-amber-100"
              >
                {locale.t("prompt_assistant.openrouter_add_credits")}
              </a>
            </div>
          {/if}

          <button
            type="button"
            disabled={busy}
            onclick={() => void confirmOpenRouterPreset()}
            class="touch-target w-full rounded-lg bg-[var(--theme-accent-600)] px-4 py-2 font-medium text-black hover:bg-[var(--theme-accent-500)] disabled:opacity-50"
          >
            {locale.t("prompt_assistant.openrouter_use_preset")}
          </button>
        </div>
      {/if}

    {:else}
      <!-- Local GGUF hardware-fit download flow -->
      <div class="mb-4 rounded-lg border border-neutral-700 bg-neutral-800/50 px-3 py-2 text-sm text-neutral-300">
        {hardwareLabel()}
      </div>

      <div class="space-y-3">
        {#each catalog as entry (entry.id)}
          {@const recommended = entry.id === promptAssistant.recommendedModelId}
          {@const installed = isInstalled(entry.id)}
          <div
            role="button"
            tabindex="0"
            class="w-full rounded-lg border p-3 text-left transition-colors cursor-pointer {selectedId ===
            entry.id
              ? 'border-[var(--theme-accent-500)] bg-neutral-800'
              : 'border-neutral-700 bg-neutral-800/30 hover:bg-neutral-800/60'}"
            onclick={() => {
              selectedId = entry.id;
              selectedVariant = promptAssistant.defaultVariantKey(entry.id);
            }}
            onkeydown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                selectedId = entry.id;
                selectedVariant = promptAssistant.defaultVariantKey(entry.id);
              }
            }}
          >
            <div class="flex items-center justify-between">
              <span class="font-medium text-neutral-100">{entry.name}</span>
              <span class="flex gap-1">
                {#if recommended}
                  <span class="rounded bg-[var(--theme-accent-600)] px-1.5 py-0.5 text-[10px] text-black">
                    {locale.t("prompt_assistant.recommended")}
                  </span>
                {/if}
                {#if installed}
                  <span class="rounded bg-green-700 px-1.5 py-0.5 text-[10px] text-white">
                    {locale.t("prompt_assistant.installed")}
                  </span>
                {/if}
              </span>
            </div>
            <p class="mt-1 text-xs text-neutral-400">{entry.best_for}</p>
            <p class="mt-1 text-[11px] text-green-400">{entry.pros}</p>
            <p class="text-[11px] text-amber-400/80">{entry.cons}</p>

            {#if selectedId === entry.id}
              <div class="mt-2 flex flex-wrap gap-1.5">
                {#each entry.variants as v}
                  {@const selectable = fits(v)}
                  {@const inRam = llmFit(v, hw) === "experts_in_ram"}
                  <button
                    type="button"
                    disabled={!selectable}
                    title={!selectable
                      ? needsLabel(v)
                      : inRam
                        ? locale.t("prompt_assistant.experts_in_ram_tip")
                        : ""}
                    class="rounded border px-2 py-0.5 text-[10px] {selectedVariant ===
                    variantKey(v)
                      ? 'border-[var(--theme-accent-500)] text-neutral-100'
                      : 'border-neutral-600 text-neutral-400'} {selectable
                      ? 'hover:text-neutral-200'
                      : 'opacity-40'}"
                    onclick={(e) => {
                      e.stopPropagation();
                      if (selectable) selectedVariant = variantKey(v);
                    }}
                  >
                    {variantLabel(v)} · {(v.size_mb / 1024).toFixed(1)} GB{#if inRam}
                      · {locale.t("prompt_assistant.experts_in_ram")}{/if}
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/each}
      </div>

      <div class="mt-4">
        {#if promptAssistant.isDownloading}
          {@const p = promptAssistant.downloadProgress}
          <div class="text-sm text-neutral-300">
            {locale.t("prompt_assistant.downloading")}
            {#if p && p.total > 0}
              <div class="mt-1 h-2 w-full overflow-hidden rounded bg-neutral-700">
                <div
                  class="h-full bg-[var(--theme-accent-500)]"
                  style="width: {((p.downloaded / p.total) * 100).toFixed(0)}%"
                ></div>
              </div>
              <span class="text-[11px] text-neutral-500">
                {(p.downloaded / 1024 / 1024).toFixed(0)} /
                {(p.total / 1024 / 1024).toFixed(0)} MB
              </span>
            {/if}
          </div>
        {:else}
          <button
            type="button"
            class="w-full rounded-lg bg-[var(--theme-accent-600)] px-4 py-2 font-medium text-black hover:bg-[var(--theme-accent-500)] disabled:opacity-50"
            disabled={!selectedId || !selectedVariant}
            onclick={() => void downloadLocal()}
          >
            {isInstalled(selectedId)
              ? locale.t("prompt_assistant.use_model")
              : locale.t("prompt_assistant.download_install")}
          </button>
        {/if}
      </div>
    {/if}
  </div>
</div>
