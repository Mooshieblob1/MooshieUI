<script lang="ts">
  import { locale } from "../../stores/locale.svelte.js";
  import type { ExtensionBridgeStatus } from "../../types/index.js";
  import {
    getExtensionBridgeStatus,
    regenerateExtensionBridgeToken,
    setExtensionBridgeSettings,
  } from "../../utils/api.js";
  import { formatPairingJson } from "../../utils/extensionBridgeLogic.js";
  import InfoTip from "../ui/InfoTip.svelte";

  /**
   * Settings for the loopback browser extension bridge (src-tauri/src/extension_bridge).
   * Persisted in extension_bridge.json so regular AppConfig saves never overwrite
   * the enabled flag or rotate the pairing token.
   */

  let status = $state<ExtensionBridgeStatus | null>(null);
  let loadError = $state<string | null>(null);
  let busy = $state(false);
  let portInput = $state(3220);
  let showToken = $state(false);
  let copied = $state<string | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  function apply(next: ExtensionBridgeStatus) {
    status = next;
    portInput = next.port;
  }

  async function load() {
    try {
      apply(await getExtensionBridgeStatus());
      loadError = null;
    } catch (e) {
      loadError = String(e);
    }
  }

  $effect(() => {
    void load();
  });

  async function save(enabled: boolean) {
    if (busy) return;
    busy = true;
    try {
      const nextPort = Math.round(Number(portInput)) || 3220;
      apply(await setExtensionBridgeSettings(enabled, nextPort));
      loadError = null;
    } catch (e) {
      loadError = String(e);
      await load();
    } finally {
      busy = false;
    }
  }

  async function regenerate() {
    if (busy) return;
    busy = true;
    try {
      apply(await regenerateExtensionBridgeToken());
      loadError = null;
    } catch (e) {
      loadError = String(e);
    } finally {
      busy = false;
    }
  }

  async function copy(key: string, value: string) {
    try {
      await navigator.clipboard.writeText(value);
    } catch {
      return;
    }
    copied = key;
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => {
      copied = null;
    }, 1500);
  }

  function mask(text: string): string {
    return showToken || !status?.token ? text : text.replaceAll(status.token, "•".repeat(12));
  }

  const pairingJson = $derived(status ? formatPairingJson(status.url, status.token) : "");
</script>

<section class="bg-neutral-900 rounded-xl border border-neutral-800 overflow-hidden mb-4">
  <div class="p-5 space-y-3">
    <div class="flex items-center">
      <h3 class="text-sm font-medium text-neutral-200">{locale.t("settings.extension.title")}</h3>
      <InfoTip text={locale.t("settings.extension.tip")} />
    </div>

    {#if loadError}
      <p class="text-xs text-red-400">{locale.t("settings.extension.load_failed", { error: loadError })}</p>
    {/if}

    {#if status}
      <div class="flex items-center justify-between pt-2 border-t border-neutral-800">
        <label for="settings-extension-enabled" class="text-xs text-neutral-300 font-medium">
          {locale.t("settings.extension.enable")}
        </label>
        <label class="relative inline-flex items-center cursor-pointer">
          <input
            id="settings-extension-enabled"
            type="checkbox"
            checked={status.enabled}
            disabled={busy}
            onchange={(e) => void save((e.currentTarget as HTMLInputElement).checked)}
            class="sr-only peer"
          />
          <div class="w-9 h-5 bg-neutral-700 peer-focus:outline-none rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-0.5 after:left-0.5 after:bg-white after:border-neutral-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-indigo-600"></div>
        </label>
      </div>

      <div class="flex items-center gap-3">
        <label for="settings-extension-port" class="text-xs text-neutral-400">
          {locale.t("settings.extension.port")}
        </label>
        <input
          id="settings-extension-port"
          type="number"
          min="1024"
          max="65535"
          bind:value={portInput}
          disabled={busy}
          onchange={() => { if (portInput !== status?.port) void save(status?.enabled ?? false); }}
          class="w-28 bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-1.5 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
        />
        {#if status.enabled && status.running}
          <span class="text-xs text-green-400 truncate">{locale.t("settings.extension.running", { url: status.url })}</span>
        {:else if status.enabled && status.error}
          <span class="text-xs text-red-400">{locale.t("settings.extension.error", { error: status.error })}</span>
        {:else}
          <span class="text-xs text-neutral-500">{locale.t("settings.extension.stopped")}</span>
        {/if}
      </div>

      {#if status.enabled}
        <div class="bg-neutral-800 rounded-lg px-3 py-2 space-y-2">
          <div class="flex items-center gap-2 min-w-0">
            <span class="flex items-center text-xs text-neutral-400 shrink-0">
              {locale.t("settings.extension.token")}
              <InfoTip text={locale.t("settings.extension.token_tip")} />
            </span>
            <input
              type={showToken ? "text" : "password"}
              readonly
              value={status.token}
              class="flex-1 min-w-0 bg-neutral-900 border border-neutral-700 rounded px-2 py-1 text-xs text-neutral-200 font-mono"
            />
            <button
              type="button"
              class="shrink-0 px-2 py-0.5 text-[10px] rounded bg-neutral-700 hover:bg-neutral-600 text-neutral-200 transition-colors"
              onclick={() => { showToken = !showToken; }}
            >{showToken ? locale.t("settings.extension.hide_token") : locale.t("settings.extension.show_token")}</button>
            <button
              type="button"
              class="shrink-0 px-2 py-0.5 text-[10px] rounded bg-neutral-700 hover:bg-neutral-600 text-neutral-200 transition-colors"
              onclick={() => copy("token", status?.token ?? "")}
            >{copied === "token" ? locale.t("common.copied") : locale.t("common.copy")}</button>
            <button
              type="button"
              class="shrink-0 px-2 py-0.5 text-[10px] rounded bg-neutral-700 hover:bg-neutral-600 text-neutral-200 transition-colors disabled:opacity-50"
              disabled={busy}
              title={locale.t("settings.extension.regenerate_hint")}
              onclick={regenerate}
            >{locale.t("settings.extension.regenerate")}</button>
          </div>
        </div>

        <div class="space-y-1">
          <div class="flex items-center justify-between">
            <span class="flex items-center text-xs text-neutral-400">
              {locale.t("settings.extension.pairing_json")}
              <InfoTip text={locale.t("settings.extension.pairing_tip")} />
            </span>
            <button
              type="button"
              class="px-2 py-0.5 text-[10px] rounded bg-neutral-700 hover:bg-neutral-600 text-neutral-200 transition-colors"
              onclick={() => copy("pairing", pairingJson)}
            >{copied === "pairing" ? locale.t("common.copied") : locale.t("common.copy")}</button>
          </div>
          <pre class="bg-neutral-950 border border-neutral-800 rounded-lg px-3 py-2 text-[11px] text-neutral-300 font-mono whitespace-pre-wrap break-all">{mask(pairingJson)}</pre>
        </div>
      {/if}
    {/if}
  </div>
</section>
