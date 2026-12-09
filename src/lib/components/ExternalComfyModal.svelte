<script lang="ts">
  import { portal } from "../utils/portal.js";
  import { locale } from "../stores/locale.svelte.js";
  import { comfyuiUpdate } from "../stores/comfyuiUpdate.svelte.js";
  import { exportLogsContent, stopComfyui } from "../utils/api.js";
  import { ipcInvoke, ipcListen, isBrowserMode } from "../utils/ipc.js";
  import {
    formatStartupTechnicalDetails,
    isCrashPayload,
    isNodeLoadFailurePayload,
    type ComfyServerErrorPayload,
  } from "../utils/comfyStartup.js";
  import ReportErrorModal from "./errors/ReportErrorModal.svelte";
  import type { FriendlyError } from "../errors/types.js";

  interface Props {
    open: boolean;
    payload: ComfyServerErrorPayload;
    serverUrl?: string;
    onclose: () => void;
    onrestarted?: () => void;
  }

  let { open, payload, serverUrl = "http://127.0.0.1:18288", onclose, onrestarted }: Props =
    $props();

  let busy = $state(false);
  let localError = $state("");
  let copied = $state(false);
  let showReport = $state(false);

  $effect(() => {
    if (open) {
      localError = "";
      copied = false;
    }
  });

  const isNodeLoadFailure = $derived(isNodeLoadFailurePayload(payload));
  const isCrash = $derived(isCrashPayload(payload));
  const updateBusy = $derived(busy || comfyuiUpdate.updating);
  const technicalDetails = $derived(formatStartupTechnicalDetails(payload));

  const port = $derived(payload.port ?? 18288);

  const title = $derived(
    isNodeLoadFailure
      ? locale.t("app.external_comfy.title_missing_nodes")
      : isCrash
        ? locale.t("app.external_comfy.title_crashed")
        : locale.t("app.external_comfy.title_already_running"),
  );

  const friendlyReportError = $derived<FriendlyError>({
    code: isCrash ? "comfyui_crashed" : "comfyui_startup_issue",
    title,
    what: isCrash
      ? locale.t("app.external_comfy.crashed_body")
      : isNodeLoadFailure
        ? locale.t("app.external_comfy.missing_nodes_body")
        : locale.t("app.external_comfy.already_running_body", { port }),
    why: payload.error ?? "",
    fixes: [],
    reportable: true,
    raw: technicalDetails || payload.error || title,
  });

  async function copyDiagnostics() {
    try {
      const logs = await exportLogsContent().catch(() => "");
      const text = logs?.trim() ? logs : technicalDetails || payload.error || title;
      await navigator.clipboard.writeText(text);
      copied = true;
      setTimeout(() => (copied = false), 2000);
    } catch {
      // Clipboard unavailable; ignore.
    }
  }

  function waitForComfyReady(timeoutMs = 120_000): Promise<void> {
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => {
        cleanup();
        reject(new Error(locale.t("generation.controlnet.install_timeout")));
      }, timeoutMs);

      let unlistenReady: (() => void) | undefined;
      let unlistenError: (() => void) | undefined;

      const cleanup = () => {
        clearTimeout(timeout);
        unlistenReady?.();
        unlistenError?.();
      };

      ipcListen("comfyui:server_ready", () => {
        cleanup();
        resolve();
      }).then((fn) => {
        unlistenReady = fn;
      });

      ipcListen("comfyui:server_error", (event: { payload?: unknown }) => {
        cleanup();
        const err =
          event.payload &&
          typeof event.payload === "object" &&
          event.payload !== null &&
          "error" in event.payload &&
          typeof (event.payload as { error?: unknown }).error === "string"
            ? (event.payload as { error: string }).error
            : locale.t("app.status.unknown_error");
        reject(new Error(err));
      }).then((fn) => {
        unlistenError = fn;
      });
    });
  }

  /**
   * Re-run the ComfyUI update through the shared store. This is the recovery
   * path for a crash caused by a half-applied update (new ComfyUI source against
   * the previous release's Python dependencies).
   */
  async function repairAndRestart() {
    if (isBrowserMode || updateBusy) return;
    busy = true;
    localError = "";
    try {
      const res = await comfyuiUpdate.repair();
      if (!res.ok) {
        localError = res.error ?? locale.t("settings.performance.comfyui_update_failed");
        return;
      }
      const result = await ipcInvoke<string>("start_comfyui");
      if (result === "already_running" || result === "skipped") {
        onrestarted?.();
        onclose();
        return;
      }
      if (result !== "spawned") {
        localError = locale.t("app.status.failed_to_start", { message: result });
        return;
      }
      onrestarted?.();
      await waitForComfyReady();
      onclose();
    } catch (e) {
      localError = String(e);
    } finally {
      busy = false;
    }
  }

  async function restartManagedComfyui() {
    busy = true;
    localError = "";
    try {
      await stopComfyui();
      const result = await ipcInvoke<string>("start_comfyui");
      if (result === "already_running" || result === "skipped") {
        onrestarted?.();
        onclose();
        return;
      }
      if (result !== "spawned") {
        localError = locale.t("app.status.failed_to_start", {
          message: result,
        });
        return;
      }
      onrestarted?.();
      await waitForComfyReady();
      onclose();
    } catch (e) {
      localError = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (open && !busy && !showReport && e.key === "Escape") {
      onclose();
    }
  }}
/>

{#if open}
  <div
    use:portal
    class="fixed inset-0 z-[220] flex items-center justify-center bg-black/80 backdrop-blur-sm p-4"
    role="dialog"
    aria-modal="true"
    aria-labelledby="external-comfy-title"
  >
    <button
      type="button"
      class="absolute inset-0 h-full w-full cursor-default"
      aria-label={locale.t("common.cancel")}
      onclick={() => { if (!busy) onclose(); }}
    ></button>

    <div
      class="relative z-10 w-full max-w-lg max-h-[90vh] overflow-y-auto rounded-xl border border-neutral-700 bg-neutral-900 p-5 shadow-2xl"
    >
      <div class="mb-3 flex items-start justify-between gap-3">
        <h2 id="external-comfy-title" class="text-base font-semibold text-neutral-100">
          {title}
        </h2>
        <button
          type="button"
          class="text-neutral-500 hover:text-neutral-200 text-lg leading-none shrink-0 disabled:opacity-50"
          onclick={onclose}
          disabled={busy}
          aria-label={locale.t("common.cancel")}
        >×</button>
      </div>

      {#if isCrash}
        <p class="text-sm text-neutral-300">
          {locale.t("app.external_comfy.crashed_body")}
        </p>
      {:else}
        <p class="text-sm text-neutral-300">
          {locale.t("app.external_comfy.found_server_prefix")}
          <span class="font-mono text-indigo-300">{serverUrl}</span>
          {locale.t("app.external_comfy.found_server_suffix")}
        </p>

        <p class="mt-3 text-sm text-neutral-400">
          {#if isNodeLoadFailure}
            {locale.t("app.external_comfy.missing_nodes_body")}
          {:else}
            {locale.t("app.external_comfy.already_running_body", { port })}
          {/if}
        </p>
      {/if}

      {#if payload.missing_nodes && payload.missing_nodes.length > 0}
        <p class="mt-2 text-xs font-mono text-amber-200/90 break-words">
          {payload.missing_nodes.join(", ")}
        </p>
      {/if}

      <div class="mt-4 rounded-lg border border-neutral-800 bg-neutral-950/60 p-3">
        <p class="text-xs font-semibold text-neutral-300">
          {locale.t("app.external_comfy.what_to_do")}
        </p>
        {#if isCrash}
          <ol class="mt-2 list-decimal list-inside space-y-1 text-xs text-neutral-400">
            <li>{locale.t("app.external_comfy.step_crashed_repair")}</li>
            <li>{locale.t("app.external_comfy.step_crashed_logs")}</li>
          </ol>
        {:else}
          <ol class="mt-2 list-decimal list-inside space-y-1 text-xs text-neutral-400">
            <li>{locale.t("app.external_comfy.step_close_apps")}</li>
            <li>{locale.t("app.external_comfy.step_kill_process")}</li>
            <li>{locale.t("app.external_comfy.step_try_again")}</li>
          </ol>
          <p class="mt-3 text-xs text-neutral-500">
            {locale.t("app.external_comfy.external_hint")}
          </p>
        {/if}
      </div>

      {#if comfyuiUpdate.updating}
        <div class="mt-3 rounded-lg border border-indigo-500/30 bg-indigo-950/30 p-3">
          <p class="flex items-center gap-2 text-xs text-indigo-200">
            <span
              class="inline-block h-3 w-3 shrink-0 animate-spin rounded-full border border-indigo-400 border-t-transparent"
            ></span>
            <span>{comfyuiUpdate.progress ?? locale.t("app.external_comfy.update_in_progress")}</span>
          </p>
          {#if comfyuiUpdate.detail}
            <p class="mt-1 truncate font-mono text-[10px] text-neutral-400" title={comfyuiUpdate.detail}>
              {comfyuiUpdate.detail}
            </p>
          {/if}
        </div>
      {/if}

      {#if technicalDetails}
        <details class="mt-4 rounded border border-neutral-800 bg-black/40 p-2">
          <summary class="cursor-pointer text-xs text-neutral-400 select-none">
            {locale.t("app.external_comfy.technical_details")}
          </summary>
          <pre
            class="mt-2 max-h-40 overflow-auto text-[10px] text-neutral-400 whitespace-pre-wrap break-words"
          >{technicalDetails}</pre>
          <button
            type="button"
            class="mt-2 rounded border border-neutral-700 bg-neutral-900 px-2.5 py-1 text-[11px] text-neutral-300 transition-colors hover:bg-neutral-800 cursor-pointer"
            onclick={copyDiagnostics}
          >
            {copied ? locale.t("errors.card.copied") : locale.t("errors.card.copy_diagnostics")}
          </button>
        </details>
      {/if}

      {#if localError}
        <p class="mt-3 text-sm text-red-400">{localError}</p>
      {/if}

      <div class="mt-5 flex flex-wrap items-center justify-between gap-2">
        <button
          type="button"
          class="px-3 py-2 rounded-lg border border-neutral-700 text-neutral-300 text-sm hover:bg-neutral-800 transition-colors cursor-pointer"
          onclick={() => (showReport = true)}
        >
          {locale.t("errors.card.report")}
        </button>
        <div class="flex flex-wrap gap-2 justify-end">
          <button
            type="button"
            class="px-4 py-2 rounded-lg border border-neutral-600 text-neutral-300 text-sm hover:bg-neutral-800 transition-colors cursor-pointer disabled:opacity-50"
            onclick={onclose}
            disabled={busy}
          >
            {locale.t("common.cancel")}
          </button>
          {#if isCrash}
            <button
              type="button"
              class="px-4 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-sm transition-colors cursor-pointer disabled:opacity-50"
              onclick={repairAndRestart}
              disabled={updateBusy}
            >
              {updateBusy
                ? locale.t("app.external_comfy.repair_busy")
                : locale.t("app.external_comfy.repair_and_restart")}
            </button>
          {:else}
            <button
              type="button"
              class="px-4 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 text-white text-sm transition-colors cursor-pointer disabled:opacity-50"
              onclick={restartManagedComfyui}
              disabled={busy}
            >
              {busy
                ? locale.t("app.external_comfy.kill_busy")
                : locale.t("app.external_comfy.kill_and_restart")}
            </button>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}

{#if showReport}
  <ReportErrorModal error={friendlyReportError} onclose={() => (showReport = false)} />
{/if}
