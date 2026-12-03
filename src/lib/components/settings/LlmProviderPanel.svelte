<script lang="ts">
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { isBrowserMode } from "../../utils/ipc.js";
  import type { LlmProviderState, OpenRouterPresetId } from "../../types/index.js";
  import { cancelLlmOauth } from "../../utils/api.js";
  import { keyEnv, toStoredKey } from "../../stores/keyEnv.svelte.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import KeyEnvToggle from "./KeyEnvToggle.svelte";
  import OpenRouterRecoveryActions from "../generation/OpenRouterRecoveryActions.svelte";
  import {
    COMFY_API_KEYS_URL,
    COMFY_CREDITS_URL,
    OPENROUTER_CREDITS_URL,
    classifyOpenRouterError,
    formatUsd,
    resolveActiveOpenRouterPreset,
    safeXaiUrl,
  } from "../../utils/openrouterUi.js";

  /**
   * Provider picker and auth row for the external LLM path.
   *
   * Every field here except the enable toggle is written by a dedicated Rust
   * command, never by a full-config save: the API key must not travel back
   * through the frontend, and the OAuth key never reaches it at all. That
   * splits ownership with SettingsPage, which keeps a config snapshot and
   * replaces the whole config on any unrelated autosave, so `onstate` mirrors
   * the authoritative snapshot back into it after each mutation.
   */

  interface Props {
    /** `config.llm_external_enabled`. The one field the provider commands do
     *  not own, because a keyless self-hosted endpoint has no key to imply it. */
    enabled: boolean;
    /** `config.llm_fallback_local`. Not secret and not part of the provider
     *  row, so like `enabled` it rides the full-config autosave. */
    fallbackLocal?: boolean;
    /** `config.llm_reasoning_effort`: "low", "medium", "high" or "default".
     *  Rides the full-config autosave like `fallbackLocal`. */
    reasoningEffort?: string;
    /** SettingsPage's autosave, used only by the toggles and the effort picker. */
    autoSave: () => Promise<void>;
    /** Re-sync SettingsPage's cached config from the authoritative snapshot. */
    onstate: (state: LlmProviderState) => void;
  }

  let {
    enabled = $bindable(),
    fallbackLocal = $bindable(false),
    reasoningEffort = $bindable("low"),
    autoSave,
    onstate,
  }: Props = $props();

  /** Providers whose models take a reasoning effort or thinking-off toggle. */
  const EFFORT_PROVIDERS = ["chatgpt", "gemini-cli", "anthropic", "openai", "xai", "xai-oauth", "openrouter", "comfy", "nous", "custom"];
  const EFFORT_LEVELS = ["low", "medium", "high", "default"] as const;
  const PRESET_IDS: readonly OpenRouterPresetId[] = ["free", "balanced", "quality"];

  /** The key field holds an environment variable name, not a key. */
  let llmEnvMode = $state(false);
  /** Collapsible power-user section for OpenRouter (manual model, API key, fallbacks). */
  let showOpenRouterAdvanced = $state(false);
  /** Collapsible optional client ID / scope overrides for xAI OAuth. */
  let showXaiAdvanced = $state(false);

  /** Ids the Rust registry knows. Base URL, default model and wire format stay
   *  server-side; the frontend only needs the id and a label. */
  const PROVIDER_IDS = [
    "chatgpt",
    "gemini-cli",
    "anthropic",
    "openai",
    "xai",
    "xai-oauth",
    "openrouter",
    "comfy",
    "nous",
    "custom",
  ] as const;

  let error = $state<string | null>(null);
  let loaded = false;
  let loadedComfyModels = false;

  const provider = $derived(promptAssistant.provider);
  const providerId = $derived(provider?.provider ?? "custom");
  const isCustom = $derived(providerId === "custom");
  const isOpenRouter = $derived(providerId === "openrouter");
  const isComfy = $derived(providerId === "comfy");
  const isCompanion = $derived(!!provider?.companion);
  /** xAI signed in rather than keyed: the only provider taking a client id. */
  const isXaiOauth = $derived(providerId === "xai-oauth");
  /** Sign-in binds a loopback listener on the machine running Rust, which in
   *  browser mode is the server rather than the user's machine. The xAI device
   *  grant is the exception: it has no redirect, so it works from either. */
  const canOauth = $derived(!!provider?.oauth && (!isBrowserMode || isXaiOauth));

  const manifest = $derived(promptAssistant.presets);
  const activeOpenRouterPreset = $derived(
    resolveActiveOpenRouterPreset(provider, manifest),
  );
  const openrouterStatus = $derived(promptAssistant.openrouterStatus);
  const errorRecovery = $derived(
    error ? classifyOpenRouterError(error, providerId) : null,
  );
  const visibleProviderIds = $derived(
    PROVIDER_IDS.filter((id) => id !== "comfy" || comfyCredits.eligible || providerId === "comfy"),
  );

  $effect(() => {
    if (loaded || promptAssistant.provider) return;
    loaded = true;
    promptAssistant.loadProvider();
  });

  $effect(() => {
    if (enabled) void comfyCredits.ensureLoaded();
  });

  $effect(() => {
    if (!enabled || !isComfy) {
      loadedComfyModels = false;
      return;
    }
    if (!loadedComfyModels && !promptAssistant.providerBusy) {
      loadedComfyModels = true;
      void promptAssistant.refreshExternalModels();
    }
  });

  $effect(() => {
    if (!enabled || !isOpenRouter) return;
    void promptAssistant.loadPresets();
    if (
      provider?.api_key_configured &&
      !promptAssistant.openrouterStatus &&
      !promptAssistant.openrouterStatusLoading &&
      !promptAssistant.openrouterStatusError
    ) {
      void promptAssistant.refreshOpenRouterStatus();
    }
  });

  function providerLabel(id: string): string {
    return locale.t(`settings.prompt_assistant.provider_${id}`);
  }

  const deviceCodeHref = $derived(
    safeXaiUrl(promptAssistant.deviceCode?.verification_uri_complete) ??
      safeXaiUrl(promptAssistant.deviceCode?.verification_uri),
  );

  function openrouterStatusText(): string {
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

  function comfyStatusText(): string {
    if (comfyCredits.loading) {
      return locale.t("prompt_assistant.comfy_checking_status");
    }
    if (comfyCredits.eligible) {
      return locale.t("prompt_assistant.comfy_status_eligible", {
        amount: formatUsd(comfyCredits.status?.effective_balance_usd ?? 0),
      });
    }
    if (comfyCredits.configured && comfyCredits.checked) {
      return locale.t("settings.cloud.comfy_not_eligible");
    }
    return locale.t("prompt_assistant.comfy_status_connected");
  }

  /** Run a provider mutation, surface its failure, then re-sync SettingsPage. */
  async function run(fn: () => Promise<void>): Promise<void> {
    error = null;
    const wasComfy = providerId === "comfy";
    try {
      await fn();
      if (promptAssistant.provider) onstate(promptAssistant.provider);
      await promptAssistant.refreshStatus();
      if (wasComfy || promptAssistant.provider?.provider === "comfy") {
        await comfyCredits.refresh();
      }
      // A save, a clear or a provider switch can each change whether the key
      // names a variable.
      void keyEnv.refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function onReasoningEffort(next: string) {
    reasoningEffort = next;
    error = null;
    try {
      await autoSave();
    } catch (e) {
      error = String(e);
    }
  }

  async function onToggleFallbackLocal(next: boolean) {
    fallbackLocal = next;
    error = null;
    try {
      await autoSave();
    } catch (e) {
      error = String(e);
    }
  }

  /** Comma or line separated, as typed; Rust drops blanks, repeats and the
   *  primary model, and caps the list. */
  function parseModelList(value: string): string[] {
    return value.split(/[,\n]/).map((m) => m.trim()).filter((m) => m.length > 0);
  }

  async function onToggleEnabled(next: boolean) {
    enabled = next;
    error = null;
    try {
      await autoSave();
      await promptAssistant.loadProvider();
      await promptAssistant.refreshStatus();
    } catch (e) {
      error = String(e);
    }
  }
</script>

<div class="border-t border-neutral-800 pt-3 mt-1 space-y-3">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <label class="flex items-center gap-3 cursor-pointer flex-1 min-w-[200px]">
      <input
        type="checkbox"
        checked={enabled}
        onchange={(e) => onToggleEnabled(e.currentTarget.checked)}
        class="accent-indigo-500 w-4 h-4 shrink-0"
      />
      <span>
        <span class="text-xs text-neutral-300 block">{locale.t('settings.prompt_assistant.external_title')}</span>
        <span class="text-[10px] text-neutral-500">{locale.t('settings.prompt_assistant.external_desc')}</span>
      </span>
    </label>
    <button
      type="button"
      onclick={() => promptAssistant.openSetupModal("choose")}
      class="shrink-0 rounded-lg border border-indigo-500/50 bg-indigo-500/10 px-2.5 py-1 text-xs font-medium text-indigo-300 hover:bg-indigo-500/20 transition-colors cursor-pointer"
    >
      {locale.t("prompt_assistant.easy_setup_button")}
    </button>
  </div>

  {#if enabled}
    <div>
      <label for="llm-provider" class="text-xs text-neutral-400 block mb-1">{locale.t('settings.prompt_assistant.provider')}</label>
      <select
        id="llm-provider"
        value={providerId}
        disabled={promptAssistant.providerBusy}
        onchange={(e) => run(() => promptAssistant.selectProvider(e.currentTarget.value))}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
      >
        {#each visibleProviderIds as id (id)}
          <option value={id}>{providerLabel(id)}</option>
        {/each}
      </select>
    </div>

    {#if isComfy}
      <!-- Comfy Credits status badge -->
      <div class="rounded-lg border border-neutral-700 bg-neutral-800/40 p-3 space-y-2">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span
            class="inline-flex items-center gap-1.5 text-xs font-medium {comfyCredits.eligible
              ? 'text-emerald-300'
              : 'text-amber-300'}"
          >
            <span
              class="h-2 w-2 rounded-full shrink-0 {comfyCredits.eligible
                ? 'bg-emerald-400'
                : 'bg-amber-400'}"
              aria-hidden="true"
            ></span>
            {comfyStatusText()}
          </span>
          <div class="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              disabled={comfyCredits.loading || promptAssistant.providerBusy}
              onclick={() => void comfyCredits.refresh()}
              class="rounded border border-neutral-700 px-1.5 py-0.5 text-[10px] text-neutral-300 hover:bg-neutral-800 disabled:opacity-40"
            >
              {locale.t("common.refresh")}
            </button>
            <a
              href={COMFY_CREDITS_URL}
              target="_blank"
              rel="noopener noreferrer"
              class="rounded border border-indigo-500/40 px-1.5 py-0.5 text-[10px] text-indigo-300 hover:bg-indigo-500/10"
            >
              {locale.t("prompt_assistant.comfy_buy_credits")}
            </a>
          </div>
        </div>
        {#if comfyCredits.status?.error}
          <p class="text-[10px] text-amber-400 break-words">{comfyCredits.status.error}</p>
        {/if}
      </div>
    {/if}

    {#if isOpenRouter}
      <!-- OpenRouter status badge + 1-click sign-in -->
      <div class="rounded-lg border border-neutral-700 bg-neutral-800/40 p-3 space-y-2.5">
        {#if provider?.api_key_configured}
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="inline-flex items-center gap-1.5 text-xs text-emerald-300 font-medium">
              <span class="h-2 w-2 rounded-full bg-emerald-400 shrink-0" aria-hidden="true"></span>
              {openrouterStatusText()}
            </span>
            <div class="flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                disabled={promptAssistant.openrouterStatusLoading || promptAssistant.providerBusy}
                onclick={() => void promptAssistant.refreshOpenRouterStatus()}
                class="rounded border border-neutral-700 px-1.5 py-0.5 text-[10px] text-neutral-300 hover:bg-neutral-800 disabled:opacity-40"
              >
                {locale.t("common.refresh")}
              </button>
              <a
                href={OPENROUTER_CREDITS_URL}
                target="_blank"
                rel="noopener noreferrer"
                class="rounded border border-indigo-500/40 px-1.5 py-0.5 text-[10px] text-indigo-300 hover:bg-indigo-500/10"
              >
                {locale.t("prompt_assistant.openrouter_add_credits_short")}
              </a>
              <button
                type="button"
                disabled={promptAssistant.providerBusy}
                onclick={() => run(() => promptAssistant.saveApiKey(""))}
                class="rounded border border-neutral-700 px-1.5 py-0.5 text-[10px] text-neutral-400 hover:bg-neutral-800 disabled:opacity-40"
              >
                {locale.t('settings.prompt_assistant.clear_key')}
              </button>
            </div>
          </div>
          {#if promptAssistant.openrouterStatusError}
            <p class="text-[10px] text-amber-400 break-words">{promptAssistant.openrouterStatusError}</p>
          {/if}
        {:else if canOauth}
          <button
            type="button"
            class="touch-target w-full rounded-lg border border-indigo-500/60 bg-indigo-500/10 px-3 py-2 text-xs font-medium text-indigo-200 hover:bg-indigo-500/20 disabled:opacity-40"
            disabled={promptAssistant.providerBusy}
            onclick={() => run(() => promptAssistant.connectOauth("openrouter"))}
          >
            {promptAssistant.providerBusy
              ? locale.t('settings.prompt_assistant.oauth_waiting')
              : locale.t('prompt_assistant.openrouter_connect_cta')}
          </button>
        {:else}
          <p class="text-[10px] text-neutral-400">{locale.t('settings.prompt_assistant.oauth_desktop_only')}</p>
        {/if}
      </div>

      <!-- Curated plain-English presets -->
      <div class="space-y-2">
        <div class="flex items-center justify-between gap-2">
          <span class="text-xs text-neutral-400">{locale.t("prompt_assistant.openrouter_presets_label")}</span>
          {#if activeOpenRouterPreset === "custom" && provider?.model}
            <span
              class="rounded border border-neutral-700 bg-neutral-800 px-1.5 py-0.5 text-[10px] text-neutral-300 truncate max-w-[200px]"
              title={provider.model}
            >
              {locale.t("prompt_assistant.preset_custom_badge")}: {provider.model}
            </span>
          {/if}
        </div>
        <div class="grid grid-cols-1 gap-2">
          {#each PRESET_IDS as id (id)}
            {@const preset = manifest?.openrouter[id]}
            {@const active = activeOpenRouterPreset === id}
            <button
              type="button"
              disabled={promptAssistant.providerBusy}
              title={preset?.primary_model ?? ""}
              onclick={() => run(() => promptAssistant.applyOpenRouterPreset(id))}
              class="w-full rounded-lg border p-2.5 text-left transition-colors disabled:opacity-50 {active
                ? 'border-indigo-500 bg-indigo-500/10'
                : 'border-neutral-700 bg-neutral-800/30 hover:bg-neutral-800/70'}"
            >
              <div class="flex flex-wrap items-center justify-between gap-1.5">
                <span class="text-xs font-medium text-neutral-100">
                  {locale.t(`prompt_assistant.preset_${id}_title`)}
                </span>
                <span class="flex flex-wrap gap-1">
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
                    <span class="rounded bg-neutral-800 px-1.5 py-0.5 text-[10px] text-neutral-300">
                      {locale.t("prompt_assistant.preset_badge_vision")}
                    </span>
                  {/if}
                  {#if preset?.supports_reasoning ?? id !== "free"}
                    <span class="rounded bg-neutral-800 px-1.5 py-0.5 text-[10px] text-neutral-300">
                      {locale.t("prompt_assistant.preset_badge_reasoning")}
                    </span>
                  {/if}
                </span>
              </div>
              <p class="mt-0.5 text-[11px] text-neutral-400">
                {locale.t(`prompt_assistant.preset_${id}_desc`)}
              </p>
            </button>
          {/each}
        </div>
      </div>

      <!-- Advanced / Custom model toggle -->
      <div>
        <button
          type="button"
          onclick={() => { showOpenRouterAdvanced = !showOpenRouterAdvanced; }}
          class="text-[11px] text-neutral-400 hover:text-neutral-200 flex items-center gap-1"
        >
          <span>{showOpenRouterAdvanced || (isBrowserMode && !provider?.api_key_configured) ? "▾" : "▸"}</span>
          <span>{locale.t("prompt_assistant.openrouter_advanced_toggle")}</span>
        </button>

        {#if showOpenRouterAdvanced || (isBrowserMode && !provider?.api_key_configured)}
          <div class="mt-2 space-y-3 rounded-lg border border-neutral-800 bg-neutral-950/50 p-3">
            <div class="space-y-1.5">
              <label for="llm-api-key" class="text-xs text-neutral-400 block">{locale.t('settings.prompt_assistant.external_key')}</label>
              <input
                id="llm-api-key"
                type={llmEnvMode ? "text" : "password"}
                value=""
                disabled={promptAssistant.providerBusy}
                onchange={(e) => {
                  const key = toStoredKey(e.currentTarget.value, llmEnvMode);
                  e.currentTarget.value = "";
                  llmEnvMode = false;
                  run(() => promptAssistant.saveApiKey(key));
                }}
                placeholder={llmEnvMode
                  ? locale.t('settings.key_env.placeholder')
                  : provider?.api_key_configured
                    ? locale.t('settings.prompt_assistant.key_replace_placeholder')
                    : "sk-or-..."}
                autocomplete="off"
                spellcheck="false"
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
              />
              <p class="text-[10px] text-neutral-500">{locale.t('settings.prompt_assistant.key_stored_hint')}</p>
              <KeyEnvToggle field="llm" bind:envMode={llmEnvMode} />
            </div>

            <div>
              <div class="flex items-center justify-between gap-2 mb-1">
                <label for="llm-model" class="text-xs text-neutral-400">{locale.t('settings.prompt_assistant.external_model')}</label>
                <button
                  type="button"
                  class="rounded border border-neutral-700 px-1.5 py-0.5 text-[10px] text-neutral-400 hover:bg-neutral-800 disabled:opacity-40"
                  disabled={promptAssistant.providerBusy}
                  onclick={() => run(() => promptAssistant.refreshExternalModels())}
                >
                  {locale.t('settings.prompt_assistant.load_models')}
                </button>
              </div>
              <input
                id="llm-model"
                type="text"
                list="llm-model-options"
                value={provider?.model ?? ""}
                disabled={promptAssistant.providerBusy}
                onchange={(e) => run(() => promptAssistant.saveModel(e.currentTarget.value))}
                placeholder="deepseek/deepseek-v4.1-flash"
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
              />
              <datalist id="llm-model-options">
                {#each promptAssistant.externalModels as model (model)}
                  <option value={model}></option>
                {/each}
              </datalist>
              <p class="text-[10px] text-neutral-500 mt-1">{locale.t('settings.prompt_assistant.model_hint')}</p>
            </div>

            <div>
              <label for="llm-fallback-models" class="text-xs text-neutral-400 block mb-1">{locale.t('settings.prompt_assistant.fallback_models')}</label>
              <input
                id="llm-fallback-models"
                type="text"
                value={(provider?.fallback_models ?? []).join(", ")}
                disabled={promptAssistant.providerBusy}
                onchange={(e) => {
                  const models = parseModelList(e.currentTarget.value);
                  run(() => promptAssistant.saveFallbackModels(models));
                }}
                placeholder={locale.t('settings.prompt_assistant.fallback_models_placeholder')}
                autocomplete="off"
                spellcheck="false"
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
              />
              <p class="text-[10px] text-neutral-500 mt-1">{locale.t('settings.prompt_assistant.fallback_models_hint')}</p>
            </div>
          </div>
        {/if}
      </div>

    {:else}
      {#if isXaiOauth}
        <div>
          <button
            type="button"
            onclick={() => { showXaiAdvanced = !showXaiAdvanced; }}
            class="text-[11px] text-neutral-400 hover:text-neutral-200 flex items-center gap-1"
          >
            <span>{showXaiAdvanced || !!provider?.xai_client_id || !!provider?.xai_scope ? "▾" : "▸"}</span>
            <span>{locale.t("prompt_assistant.xai_advanced_toggle")}</span>
          </button>
          {#if showXaiAdvanced || !!provider?.xai_client_id || !!provider?.xai_scope}
            <div class="mt-2 space-y-1.5 rounded-lg border border-neutral-800 bg-neutral-950/50 p-3">
              <label for="llm-xai-client-id" class="text-xs text-neutral-400 block">{locale.t('settings.prompt_assistant.xai_client_id')}</label>
              <input
                id="llm-xai-client-id"
                type="text"
                value={provider?.xai_client_id ?? ""}
                disabled={promptAssistant.providerBusy}
                onchange={(e) => {
                  const id = e.currentTarget.value;
                  run(() => promptAssistant.saveXaiClient(id, provider?.xai_scope ?? ""));
                }}
                placeholder={provider?.xai_client_id_default ?? ""}
                autocomplete="off"
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
              />
              <p class="text-[10px] text-neutral-500">{locale.t('settings.prompt_assistant.xai_client_id_hint')}</p>
              <label for="llm-xai-scope" class="text-xs text-neutral-400 block pt-1">{locale.t('settings.prompt_assistant.xai_scope')}</label>
              <input
                id="llm-xai-scope"
                type="text"
                value={provider?.xai_scope ?? ""}
                disabled={promptAssistant.providerBusy}
                onchange={(e) => {
                  const scope = e.currentTarget.value;
                  run(() => promptAssistant.saveXaiClient(provider?.xai_client_id ?? "", scope));
                }}
                placeholder={locale.t('settings.prompt_assistant.xai_scope_placeholder')}
                autocomplete="off"
                class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
              />
              <p class="text-[10px] text-neutral-500">{locale.t('settings.prompt_assistant.xai_scope_hint')}</p>
            </div>
          {/if}
        </div>
      {/if}

      {#if isCustom}
        <div>
          <label for="llm-base-url" class="text-xs text-neutral-400 block mb-1">{locale.t('settings.prompt_assistant.external_url')}</label>
          <input
            id="llm-base-url"
            type="text"
            value={provider?.base_url ?? ""}
            disabled={promptAssistant.providerBusy}
            onchange={(e) => run(() => promptAssistant.saveBaseUrl(e.currentTarget.value))}
            placeholder="http://localhost:1234/v1"
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
          />
        </div>
      {/if}

      {#if isCompanion}
        <div class="space-y-2 rounded-lg border border-neutral-700 p-3">
          <p class="text-xs text-neutral-300">{locale.t('settings.prompt_assistant.companion_hint')}</p>
          {#if providerId === 'gemini-cli'}
            <p class="text-xs text-neutral-400">{locale.t('settings.prompt_assistant.gemini_companion_hint')}</p>
          {/if}
          <p class="text-xs text-neutral-400">{locale.t('settings.prompt_assistant.companion_audio')}</p>
          {#if provider?.signed_in}
            <p class="text-xs text-green-400">{locale.t('settings.prompt_assistant.companion_signed_in')}</p>
          {/if}
          {#if canOauth}
            <div class="flex flex-wrap gap-2">
              <button
                type="button"
                class="touch-target rounded-lg border border-indigo-500/60 px-3 py-2 text-xs text-indigo-300 hover:bg-indigo-500/10 disabled:opacity-40"
                disabled={promptAssistant.providerBusy}
                onclick={() => run(() => promptAssistant.connectOauth(providerId))}
              >{promptAssistant.oauthBusy
                  ? locale.t('settings.prompt_assistant.companion_waiting')
                  : locale.t('settings.prompt_assistant.oauth_connect', { provider: providerLabel(providerId) })}</button>
              {#if promptAssistant.oauthBusy}
                <button type="button" class="touch-target rounded-lg border border-neutral-700 px-3 py-2 text-xs text-neutral-300" onclick={async () => {
                  try { await cancelLlmOauth(); } catch (e) { error = String(e); }
                }}>{locale.t('common.cancel')}</button>
              {:else if provider?.signed_in}
                <button type="button" class="touch-target rounded-lg border border-neutral-700 px-3 py-2 text-xs text-neutral-300" onclick={() => run(() => promptAssistant.saveApiKey(''))}>{locale.t('settings.prompt_assistant.companion_sign_out')}</button>
              {/if}
            </div>
          {:else}
            <p class="text-xs text-neutral-400">{locale.t('settings.prompt_assistant.companion_desktop')}</p>
          {/if}
        </div>
      {:else}
        <div class="space-y-1.5">
          <div class="flex items-center justify-between gap-2">
            <label for="llm-api-key" class="text-xs text-neutral-400">{locale.t('settings.prompt_assistant.external_key')}</label>
            {#if provider?.api_key_configured}
              <span class="flex items-center gap-1.5 shrink-0">
                <span class="text-[10px] text-green-400">{locale.t('settings.prompt_assistant.key_configured')}</span>
                <button
                  type="button"
                  class="rounded border border-neutral-700 px-1.5 py-0.5 text-[10px] text-neutral-400 hover:bg-neutral-800 disabled:opacity-40"
                  disabled={promptAssistant.providerBusy}
                  onclick={() => run(() => promptAssistant.saveApiKey(""))}
                >
                  {locale.t('settings.prompt_assistant.clear_key')}
                </button>
              </span>
            {/if}
          </div>
          <input
            id="llm-api-key"
            type={llmEnvMode ? "text" : "password"}
            value=""
            disabled={promptAssistant.providerBusy}
            onchange={(e) => {
              const key = toStoredKey(e.currentTarget.value, llmEnvMode);
              e.currentTarget.value = "";
              llmEnvMode = false;
              run(() => promptAssistant.saveApiKey(key));
            }}
            placeholder={llmEnvMode
              ? locale.t('settings.key_env.placeholder')
              : provider?.api_key_configured
                ? locale.t('settings.prompt_assistant.key_replace_placeholder')
                : isComfy
                  ? 'ck_...'
                  : 'sk-...'}
            autocomplete="off"
            spellcheck="false"
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
          />
          <p class="text-[10px] text-neutral-500">
            {isCustom
              ? locale.t('settings.prompt_assistant.external_key_hint')
              : locale.t('settings.prompt_assistant.key_stored_hint')}
          </p>
          {#if isComfy}
            <div class="flex flex-wrap items-center gap-2 pt-0.5 text-[10px]">
              <a
                href={COMFY_API_KEYS_URL}
                target="_blank"
                rel="noopener noreferrer"
                class="text-indigo-300 underline hover:text-indigo-200"
              >
                {locale.t('prompt_assistant.comfy_get_key')}
              </a>
              <span class="text-neutral-600" aria-hidden="true">·</span>
              <a
                href={COMFY_CREDITS_URL}
                target="_blank"
                rel="noopener noreferrer"
                class="text-indigo-300 underline hover:text-indigo-200"
              >
                {locale.t('prompt_assistant.comfy_buy_credits')}
              </a>
            </div>
          {/if}
          <KeyEnvToggle field="llm" bind:envMode={llmEnvMode} />

          {#if provider?.oauth}
            {#if canOauth}
              <button
                type="button"
                class="rounded-lg border border-indigo-500/60 px-2 py-1 text-[11px] text-indigo-300 hover:bg-indigo-500/10 disabled:opacity-40"
                disabled={promptAssistant.providerBusy}
                onclick={() => run(() => promptAssistant.connectOauth(providerId))}
              >
                {promptAssistant.providerBusy
                  ? locale.t('settings.prompt_assistant.oauth_waiting')
                  : locale.t('settings.prompt_assistant.oauth_connect', { provider: providerLabel(providerId) })}
              </button>
              {#if promptAssistant.deviceCode}
                <div class="rounded-lg border border-indigo-500/40 bg-indigo-500/5 px-2 py-2 space-y-1">
                  <p class="text-[10px] text-neutral-400">{locale.t('settings.prompt_assistant.device_code_title')}</p>
                  <p class="font-mono text-sm tracking-widest text-indigo-200 select-all">{promptAssistant.deviceCode.user_code}</p>
                  {#if deviceCodeHref}
                    <a
                      href={deviceCodeHref}
                      target="_blank"
                      rel="noopener noreferrer"
                      class="text-[10px] text-indigo-300 underline break-all"
                    >
                      {promptAssistant.deviceCode.verification_uri}
                    </a>
                  {:else}
                    <p class="text-[10px] text-neutral-400 break-all select-all">{promptAssistant.deviceCode.verification_uri}</p>
                  {/if}
                </div>
              {/if}
            {:else}
              <p class="text-[10px] text-neutral-500">{locale.t('settings.prompt_assistant.oauth_desktop_only')}</p>
            {/if}
          {/if}
        </div>
      {/if}

      <div>
        <div class="flex items-center justify-between gap-2 mb-1">
          <label for="llm-model" class="text-xs text-neutral-400">{locale.t('settings.prompt_assistant.external_model')}</label>
          <button
            type="button"
            class="rounded border border-neutral-700 px-1.5 py-0.5 text-[10px] text-neutral-400 hover:bg-neutral-800 disabled:opacity-40"
            disabled={promptAssistant.providerBusy}
            onclick={() => run(() => promptAssistant.refreshExternalModels())}
          >
            {locale.t('settings.prompt_assistant.load_models')}
          </button>
        </div>
        <input
          id="llm-model"
          type="text"
          list="llm-model-options"
          value={provider?.model ?? ""}
          disabled={promptAssistant.providerBusy}
          onchange={(e) => run(() => promptAssistant.saveModel(e.currentTarget.value))}
          placeholder={isCompanion
            ? locale.t('settings.prompt_assistant.companion_auto_model')
            : isComfy
              ? 'google/gemini-3.5-flash'
              : 'gpt-4o-mini'}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
        />
        <datalist id="llm-model-options">
          {#each promptAssistant.externalModels as model (model)}
            <option value={model}></option>
          {/each}
        </datalist>
        <p class="text-[10px] text-neutral-500 mt-1">{locale.t(isCompanion ? 'settings.prompt_assistant.companion_model_hint' : 'settings.prompt_assistant.model_hint')}</p>
      </div>

      {#if !isCompanion}
        <div>
          <label for="llm-fallback-models" class="text-xs text-neutral-400 block mb-1">{locale.t('settings.prompt_assistant.fallback_models')}</label>
          <input
            id="llm-fallback-models"
            type="text"
            value={(provider?.fallback_models ?? []).join(", ")}
            disabled={promptAssistant.providerBusy}
            onchange={(e) => {
              const models = parseModelList(e.currentTarget.value);
              run(() => promptAssistant.saveFallbackModels(models));
            }}
            placeholder={locale.t('settings.prompt_assistant.fallback_models_placeholder')}
            autocomplete="off"
            spellcheck="false"
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
          />
          <p class="text-[10px] text-neutral-500 mt-1">{locale.t('settings.prompt_assistant.fallback_models_hint')}</p>
        </div>
      {/if}
    {/if}

    {#if !isCompanion}
      <label class="flex items-center justify-between gap-3 cursor-pointer">
        <span>
          <span class="text-xs text-neutral-300 block">{locale.t('settings.prompt_assistant.fallback_local')}</span>
          <span class="text-[10px] text-neutral-500">{locale.t('settings.prompt_assistant.fallback_local_desc')}</span>
        </span>
        <input
          type="checkbox"
          checked={fallbackLocal}
          onchange={(e) => onToggleFallbackLocal(e.currentTarget.checked)}
          class="accent-indigo-500 w-4 h-4 shrink-0"
        />
      </label>
    {/if}

    {#if EFFORT_PROVIDERS.includes(providerId)}
      <div>
        <label for="llm-reasoning-effort" class="text-xs text-neutral-400 block mb-1">{locale.t('settings.prompt_assistant.reasoning_effort')}</label>
        <select
          id="llm-reasoning-effort"
          value={reasoningEffort || "low"}
          onchange={(e) => onReasoningEffort(e.currentTarget.value)}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
        >
          {#each EFFORT_LEVELS as level (level)}
            <option value={level}>{locale.t(`settings.prompt_assistant.reasoning_effort_${level}`)}</option>
          {/each}
        </select>
        <p class="text-[10px] text-neutral-500 mt-1">{locale.t('settings.prompt_assistant.reasoning_effort_hint')}</p>
      </div>
    {/if}

    {#if promptAssistant.status?.describe_model}
      {@const describeId = promptAssistant.status.describe_model}
      {@const describeName = promptAssistant.catalog.find((e) => e.id === describeId)?.name ?? describeId}
      <div class="flex items-center justify-between gap-2 rounded-lg border border-neutral-800 bg-neutral-950/60 px-2.5 py-1.5">
        <span class="text-xs text-neutral-300">{locale.t('generation.interrogate.describe.title')}</span>
        <span
          class="rounded border px-1.5 py-0.5 text-[10px] {promptAssistant.status.external_vision === false
            ? 'border-sky-500/40 bg-sky-500/10 text-sky-300'
            : 'border-neutral-700 bg-neutral-800 text-neutral-300'}"
          title={locale.t(
            promptAssistant.status.external_vision === false
              ? 'generation.interrogate.describe.local_route_tip'
              : 'generation.interrogate.describe.fallback_route_tip',
            { name: describeName },
          )}
        >{describeName}</span>
      </div>
    {/if}

    {#if error}
      <div>
        <p class="text-[10px] text-red-400 break-words">{error}</p>
        {#if errorRecovery}
          <OpenRouterRecoveryActions kind={errorRecovery} onResolved={() => { error = null; }} />
        {/if}
      </div>
    {/if}
  {/if}
</div>
