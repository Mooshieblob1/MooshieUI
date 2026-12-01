<script lang="ts">
  import { portal } from "../../utils/portal.js";
  import { openExternalUrl } from "../../utils/openExternal.js";
  import { parseColabPairing, testRemoteWorker } from "../../utils/api.js";
  import { locale } from "../../stores/locale.svelte.js";
  import type {
    ColabPairingPayload,
    GpuWorkerConfig,
    RemoteWorkerProbeResult,
  } from "../../types/index.js";

  const COLAB_NOTEBOOK_URL =
    "https://colab.research.google.com/github/Mooshieblob1/MooshieUI/blob/main/colab/mooshieui_colab_worker.ipynb";

  interface Props {
    open: boolean;
    onClose: () => void;
    onConnected: (worker: GpuWorkerConfig) => Promise<void> | void;
  }

  let { open, onClose, onConnected }: Props = $props();

  let paidConfirmed = $state(false);
  let pairingInput = $state("");
  let parseError = $state<string | null>(null);
  let parsedPayload = $state<ColabPairingPayload | null>(null);
  let manualOpen = $state(false);
  let manualUrl = $state("");
  let manualToken = $state("");
  let showToken = $state(false);
  let label = $state("Colab GPU");
  let idleMinutes = $state<number>(15);
  let testing = $state(false);
  let probeResult = $state<RemoteWorkerProbeResult | null>(null);
  let copiedNotebook = $state(false);
  let parseSeq = 0;

  $effect(() => {
    if (open) {
      parseError = null;
      probeResult = null;
      copiedNotebook = false;
    }
  });

  const effectiveUrl = $derived((parsedPayload?.url ?? manualUrl).trim());
  const effectiveToken = $derived((parsedPayload?.token ?? manualToken).trim());
  const canConnect = $derived(
    paidConfirmed &&
      effectiveUrl.startsWith("https://") &&
      effectiveToken.length >= 16 &&
      !testing,
  );

  async function handlePairingInput(raw: string) {
    pairingInput = raw;
    probeResult = null;
    const trimmed = raw.trim();
    if (!trimmed) {
      parsedPayload = null;
      parseError = null;
      return;
    }
    const seq = ++parseSeq;
    try {
      const payload = await parseColabPairing(trimmed);
      if (seq !== parseSeq) return;
      parsedPayload = payload;
      parseError = null;
      manualUrl = payload.url;
      manualToken = payload.token;
      if (payload.label) label = payload.label;
      if (payload.idle_minutes != null) idleMinutes = payload.idle_minutes;
    } catch (e: any) {
      if (seq !== parseSeq) return;
      parsedPayload = null;
      parseError = e?.message ?? String(e);
    }
  }

  async function copyNotebookUrl() {
    try {
      await navigator.clipboard.writeText(COLAB_NOTEBOOK_URL);
      copiedNotebook = true;
      setTimeout(() => {
        copiedNotebook = false;
      }, 2000);
    } catch {
      // Clipboard may be restricted in non-HTTPS contexts.
    }
  }

  async function handleTestAndConnect() {
    if (!canConnect) return;
    testing = true;
    probeResult = null;
    try {
      const res = await testRemoteWorker(effectiveUrl, effectiveToken);
      probeResult = res;
      if (res.ok) {
        const resolvedIdle = res.colab_status?.idle_shutdown_minutes ?? idleMinutes;
        const worker: GpuWorkerConfig = {
          gpu_index: 0,
          port: null,
          enabled: true,
          label: label.trim() || res.device_name || locale.t("settings.gpu.colab.default_label"),
          vram_mode: null,
          remote_url: res.normalized_url,
          on_demand: true,
          auth_token: effectiveToken,
          provider: "colab",
          idle_shutdown_minutes: resolvedIdle,
        };
        await onConnected(worker);
        onClose();
      }
    } catch (e: any) {
      probeResult = {
        ok: false,
        normalized_url: effectiveUrl,
        error: e?.message ?? String(e),
      };
    } finally {
      testing = false;
    }
  }
</script>

{#if open}
  <div
    use:portal
    data-modal-open
    role="dialog"
    aria-modal="true"
    aria-labelledby="colab-connect-title"
    tabindex="-1"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm"
    onclick={(e) => {
      if (e.target === e.currentTarget) onClose();
    }}
    onkeydown={(e) => {
      if (e.key === "Escape") onClose();
    }}
  >
    <div class="w-full max-w-lg rounded-2xl border border-neutral-800 bg-neutral-900 shadow-2xl overflow-hidden">
      <div class="flex items-center justify-between border-b border-neutral-800 px-5 py-4">
        <div class="flex items-center gap-2">
          <span class="rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
            {locale.t("settings.gpu.colab.badge")}
          </span>
          <h3 id="colab-connect-title" class="text-sm font-semibold text-neutral-100">
            {locale.t("settings.gpu.colab.modal_title")}
          </h3>
        </div>
        <button
          type="button"
          class="rounded-lg p-1 text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200"
          aria-label={locale.t("common.close")}
          onclick={onClose}
        >
          <svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <path d="M18 6 6 18M6 6l12 12" />
          </svg>
        </button>
      </div>

      <div class="max-h-[75vh] overflow-y-auto p-5 space-y-4">
        <label class="flex items-start gap-2.5 rounded-xl border border-amber-500/30 bg-amber-500/10 p-3 cursor-pointer">
          <input
            type="checkbox"
            bind:checked={paidConfirmed}
            class="mt-0.5 accent-amber-500"
          />
          <span class="text-xs text-amber-200 leading-relaxed">
            {locale.t("settings.gpu.colab.tos_confirm")}
          </span>
        </label>

        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={!paidConfirmed}
            class="inline-flex items-center gap-1.5 rounded-lg bg-amber-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-amber-500 disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
            onclick={() => openExternalUrl(COLAB_NOTEBOOK_URL)}
            title={locale.t("settings.gpu.colab.open_notebook_tip")}
          >
            {locale.t("settings.gpu.colab.open_notebook")}
          </button>
          <button
            type="button"
            class="rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-1.5 text-xs text-neutral-200 hover:border-indigo-500 transition-colors"
            onclick={copyNotebookUrl}
          >
            {copiedNotebook ? locale.t("common.copied") : locale.t("settings.gpu.colab.copy_notebook_url")}
          </button>
        </div>

        <div>
          <label for="colab-pairing-input" class="block text-xs text-neutral-300 mb-1">
            {locale.t("settings.gpu.colab.pairing_label")}
          </label>
          <textarea
            id="colab-pairing-input"
            rows="3"
            value={pairingInput}
            oninput={(e) => handlePairingInput((e.target as HTMLTextAreaElement).value)}
            placeholder="mooshie-colab:eyJ2IjoxLCJ1cmwiOiJodHRwczovLy4uLiJ9"
            spellcheck="false"
            class="w-full rounded-lg border border-neutral-700 bg-neutral-950 px-3 py-2 text-xs font-mono text-neutral-100 placeholder-neutral-600 focus:border-indigo-500 focus:outline-none"
          ></textarea>
          {#if parseError}
            <p class="mt-1 text-[11px] text-red-400">{parseError}</p>
          {:else if parsedPayload}
            <div class="mt-2 flex flex-wrap items-center gap-2 rounded-lg border border-emerald-500/30 bg-emerald-500/10 px-2.5 py-1.5 text-[11px] text-emerald-300">
              <span>{parsedPayload.label || locale.t("settings.gpu.colab.default_label")}</span>
              {#if parsedPayload.drive_mounted}
                <span class="rounded bg-emerald-500/20 px-1.5 py-0.5 text-[10px]">
                  {locale.t("settings.gpu.colab.drive_mounted")}
                </span>
              {/if}
              {#if parsedPayload.idle_minutes != null}
                <span class="rounded bg-neutral-800/80 px-1.5 py-0.5 text-[10px] text-neutral-200">
                  {parsedPayload.idle_minutes === 0
                    ? locale.t("settings.gpu.colab.idle_off")
                    : locale.t("settings.gpu.colab.idle_minutes", { minutes: String(parsedPayload.idle_minutes) })}
                </span>
              {/if}
            </div>
          {/if}
        </div>

        <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-3 space-y-2.5">
          <button
            type="button"
            class="flex w-full items-center justify-between text-xs font-medium text-neutral-300 hover:text-neutral-100"
            onclick={() => (manualOpen = !manualOpen)}
          >
            <span>{locale.t("settings.gpu.colab.manual_toggle")}</span>
            <span class="text-neutral-500">{manualOpen ? "−" : "+"}</span>
          </button>

          {#if manualOpen}
            <div class="space-y-2.5 pt-1">
              <label class="block text-[11px] text-neutral-400">
                {locale.t("settings.gpu.field.remote_url")}
                <input
                  type="url"
                  value={manualUrl}
                  oninput={(e) => {
                    manualUrl = (e.target as HTMLInputElement).value;
                    parsedPayload = null;
                    probeResult = null;
                  }}
                  placeholder="https://example.trycloudflare.com"
                  class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs font-mono text-neutral-100 focus:border-indigo-500 focus:outline-none"
                />
              </label>

              <div>
                <div class="text-[11px] text-neutral-400 mb-1">
                  {locale.t("settings.gpu.colab.bearer_token")}
                </div>
                <div class="flex items-center gap-1.5">
                  <input
                    type={showToken ? "text" : "password"}
                    value={manualToken}
                    oninput={(e) => {
                      manualToken = (e.target as HTMLInputElement).value;
                      parsedPayload = null;
                      probeResult = null;
                    }}
                    placeholder={locale.t("settings.gpu.colab.bearer_token_placeholder")}
                    autocomplete="off"
                    spellcheck="false"
                    class="flex-1 rounded border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs font-mono text-neutral-100 focus:border-indigo-500 focus:outline-none"
                  />
                  <button
                    type="button"
                    class="rounded border border-neutral-700 bg-neutral-800 px-2 py-1.5 text-[11px] text-neutral-300 hover:border-indigo-500"
                    onclick={() => (showToken = !showToken)}
                  >
                    {showToken ? locale.t("settings.gpu.colab.token_hide") : locale.t("settings.gpu.colab.token_show")}
                  </button>
                </div>
              </div>

              <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                <label class="text-[11px] text-neutral-400">
                  {locale.t("settings.gpu.field.label")}
                  <input
                    type="text"
                    bind:value={label}
                    class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
                  />
                </label>

                <label class="text-[11px] text-neutral-400">
                  {locale.t("settings.gpu.colab.idle_shutdown")}
                  <select
                    bind:value={idleMinutes}
                    class="mt-1 w-full rounded border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
                  >
                    <option value={5}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "5" })}</option>
                    <option value={15}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "15" })}</option>
                    <option value={30}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "30" })}</option>
                    <option value={60}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "60" })}</option>
                    <option value={120}>{locale.t("settings.gpu.colab.idle_minutes", { minutes: "120" })}</option>
                    <option value={0}>{locale.t("settings.gpu.colab.idle_off")}</option>
                  </select>
                </label>
              </div>
            </div>
          {/if}
        </div>

        {#if probeResult && !probeResult.ok}
          <p class="rounded-lg border border-red-500/40 bg-red-500/10 px-3 py-2 text-xs text-red-300">
            {probeResult.error || locale.t("settings.gpu.test_failed", { error: "Unknown error" })}
          </p>
        {/if}
      </div>

      <div class="flex items-center justify-end gap-2 border-t border-neutral-800 px-5 py-3.5">
        <button
          type="button"
          class="rounded-lg border border-neutral-700 px-3 py-1.5 text-xs text-neutral-300 hover:bg-neutral-800"
          onclick={onClose}
        >
          {locale.t("common.cancel")}
        </button>
        <button
          type="button"
          disabled={!canConnect}
          class="rounded-lg bg-indigo-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
          onclick={handleTestAndConnect}
        >
          {testing ? locale.t("settings.gpu.testing") : locale.t("settings.gpu.colab.test_connect")}
        </button>
      </div>
    </div>
  </div>
{/if}
