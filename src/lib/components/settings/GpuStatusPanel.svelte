<script lang="ts">
  import { getGpuStats, getColabWorkerStatus, stopColabWorker } from "../../utils/api.js";
  import { locale } from "../../stores/locale.svelte.js";
  import type { ColabWorkerStatus, GpuStats } from "../../types/index.js";

  let gpus = $state<GpuStats[]>([]);
  let colabStatuses = $state<Record<number, ColabWorkerStatus>>({});
  let stopConfirmWorkerId = $state<number | null>(null);
  let stoppingWorkerId = $state<number | null>(null);
  let error = $state<string | null>(null);
  let loading = $state(true);
  let timer: ReturnType<typeof setInterval> | undefined;

  async function refresh() {
    try {
      gpus = await getGpuStats();
      error = null;
      const colabWorkers = gpus.filter(
        (g) =>
          g.worker?.provider === "colab" &&
          (g.worker.status === "idle" || g.worker.status === "running"),
      );
      if (colabWorkers.length > 0) {
        const entries = await Promise.all(
          colabWorkers.map(async (g) => {
            const wid = g.worker!.worker_id;
            const st = await getColabWorkerStatus(wid).catch(() => null);
            return [wid, st] as const;
          }),
        );
        const next: Record<number, ColabWorkerStatus> = {};
        for (const [wid, st] of entries) {
          if (st) next[wid] = st;
        }
        colabStatuses = next;
      } else {
        colabStatuses = {};
      }
    } catch (e: any) {
      error = e?.message ?? locale.t("settings.gpu.fetch_failed");
    } finally {
      loading = false;
    }
  }

  async function handleStopColab(workerId: number) {
    stoppingWorkerId = workerId;
    try {
      await stopColabWorker(workerId);
      stopConfirmWorkerId = null;
      await refresh();
    } catch (e: any) {
      error = e?.message ?? String(e);
    } finally {
      stoppingWorkerId = null;
    }
  }

  $effect(() => {
    refresh();
    timer = setInterval(refresh, 5000);
    return () => {
      if (timer) clearInterval(timer);
    };
  });

  function vramPercent(gpu: GpuStats): number {
    if (!gpu.vram_total_mb) return 0;
    return Math.round((gpu.vram_used_mb / gpu.vram_total_mb) * 100);
  }

  function statusColor(status: string | undefined): string {
    if (!status) return "bg-neutral-600";
    if (status === "running") return "bg-green-500";
    if (status === "idle") return "bg-indigo-500";
    if (status === "starting") return "bg-amber-500";
    if (status === "error") return "bg-red-500";
    return "bg-neutral-600";
  }

  function statusLabel(status: string | undefined): string {
    if (!status) return locale.t("settings.gpu.no_worker");
    if (status === "running") return locale.t("settings.gpu.status_running");
    if (status === "idle") return locale.t("settings.gpu.status_idle");
    if (status === "starting") return locale.t("settings.gpu.status_starting");
    if (status === "error") return locale.t("settings.gpu.status_error");
    return status;
  }

  function vramBarColor(pct: number): string {
    if (pct > 90) return "bg-red-500";
    if (pct > 70) return "bg-amber-500";
    return "bg-indigo-500";
  }

  function tempColor(temp: number): string {
    if (temp > 85) return "text-red-400";
    if (temp > 70) return "text-amber-400";
    return "text-neutral-300";
  }
</script>

{#if loading}
  <div class="flex items-center gap-2 text-neutral-500 text-sm py-3">
    <svg class="w-4 h-4 animate-spin" xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 24 24">
      <circle class="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4"></circle>
      <path class="opacity-75" fill="currentColor" d="M4 12a8 8 0 018-8V0C5.373 0 0 5.373 0 12h4z"></path>
    </svg>
    {locale.t("settings.gpu.loading")}
  </div>
{:else if error}
  <div class="text-sm text-red-400 py-2">{error}</div>
{:else if gpus.length === 0}
  <div class="text-sm text-neutral-500 py-2">{locale.t("settings.gpu.none")}</div>
{:else}
  <div class="space-y-3">
    {#each gpus as gpu (gpu.index)}
      <div class="bg-neutral-800/60 border border-neutral-700/50 rounded-lg p-4 space-y-3">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2 min-w-0">
            {#if gpu.worker?.is_remote}
              <span class="text-sm font-medium text-neutral-100 shrink-0">{gpu.worker.label || locale.t("settings.gpu.remote_default_label")}</span>
              <span class="rounded bg-indigo-500/20 px-1.5 py-0.5 text-[10px] font-medium text-indigo-300 shrink-0">{locale.t("settings.gpu.remote_badge")}</span>
              {#if gpu.worker.provider === "colab"}
                <span class="rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-medium text-amber-300 shrink-0">{locale.t("settings.gpu.colab.badge")}</span>
              {/if}
              {#if gpu.worker.on_demand}
                <span class="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-300 shrink-0">{locale.t("settings.gpu.on_demand")}</span>
              {/if}
              <span class="text-xs text-neutral-400 truncate">{gpu.name}</span>
            {:else}
              <span class="text-sm font-medium text-neutral-100">{locale.t("settings.gpu.label", { index: String(gpu.index) })}</span>
              <span class="text-xs text-neutral-400 truncate max-w-[200px]">{gpu.name}</span>
            {/if}
          </div>
          <div class="flex items-center gap-2">
            {#if gpu.worker}
              <span class="inline-flex items-center gap-1.5 text-xs text-neutral-300">
                <span class="w-2 h-2 rounded-full {statusColor(gpu.worker.status)}"></span>
                {statusLabel(gpu.worker.status)}
                {#if gpu.worker.reserved}
                  <span class="text-amber-400 text-[10px]">{locale.t("settings.gpu.busy")}</span>
                {/if}
              </span>
            {:else}
              <span class="inline-flex items-center gap-1.5 text-xs text-neutral-500">
                <span class="w-2 h-2 rounded-full bg-neutral-600"></span>
                {locale.t("settings.gpu.no_worker")}
              </span>
            {/if}
          </div>
        </div>

        <div>
          <div class="flex items-center justify-between text-[11px] mb-1">
            <span class="text-neutral-400">{locale.t("settings.gpu.vram")}</span>
            {#if gpu.vram_total_mb > 0}
              <span class="text-neutral-300">{gpu.vram_used_mb} / {gpu.vram_total_mb} MiB ({vramPercent(gpu)}%)</span>
            {:else}
              <span class="text-neutral-500">—</span>
            {/if}
          </div>
          <div class="w-full h-2 bg-neutral-700 rounded-full overflow-hidden">
            <div
              class="h-full rounded-full transition-all duration-500 {vramBarColor(vramPercent(gpu))}"
              style="width: {vramPercent(gpu)}%"
            ></div>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-3 text-[11px]">
          {#if gpu.worker?.is_remote}
            {@const colab = gpu.worker.provider === "colab" ? colabStatuses[gpu.worker.worker_id] : undefined}
            {#if gpu.worker.remote_url}
              <span class="font-mono text-neutral-400 truncate">{gpu.worker.remote_url}</span>
            {/if}
            {#if colab}
              {#if colab.drive_mounted}
                <span class="rounded bg-emerald-500/15 px-1.5 py-0.5 text-[10px] text-emerald-300">
                  {locale.t("settings.gpu.colab.drive_mounted")}
                </span>
              {/if}
              <span class="text-neutral-400">
                {#if colab.idle_shutdown_minutes === 0}
                  {locale.t("settings.gpu.colab.idle_off")}
                {:else if colab.idle_seconds_remaining != null}
                  {locale.t("settings.gpu.colab.idle_remaining", {
                    minutes: String(Math.max(1, Math.ceil(colab.idle_seconds_remaining / 60))),
                  })}
                {:else}
                  {locale.t("settings.gpu.colab.idle_minutes", { minutes: String(colab.idle_shutdown_minutes) })}
                {/if}
              </span>
              <div class="ml-auto flex items-center gap-2">
                {#if stopConfirmWorkerId === gpu.worker.worker_id}
                  <button
                    type="button"
                    disabled={stoppingWorkerId === gpu.worker.worker_id}
                    class="rounded bg-red-600 px-2 py-0.5 text-[10px] font-medium text-white hover:bg-red-500 disabled:opacity-50"
                    onclick={() => handleStopColab(gpu.worker!.worker_id)}
                  >
                    {stoppingWorkerId === gpu.worker.worker_id ? locale.t("settings.gpu.colab.stopping") : locale.t("settings.gpu.colab.confirm_stop")}
                  </button>
                  <button
                    type="button"
                    class="text-[10px] text-neutral-400 hover:text-neutral-200"
                    onclick={() => (stopConfirmWorkerId = null)}
                  >
                    {locale.t("common.cancel")}
                  </button>
                {:else}
                  <button
                    type="button"
                    class="rounded border border-red-500/40 bg-red-500/10 px-2 py-0.5 text-[10px] text-red-300 hover:border-red-400"
                    onclick={() => (stopConfirmWorkerId = gpu.worker!.worker_id)}
                  >
                    {locale.t("settings.gpu.colab.stop_runtime")}
                  </button>
                {/if}
              </div>
            {/if}
          {:else}
            <div class="flex items-center gap-1.5">
              <span class="text-neutral-500">{locale.t("settings.gpu.utilization")}</span>
              <span class="text-neutral-200 font-medium">{gpu.gpu_util}%</span>
            </div>
            <div class="flex items-center gap-1.5">
              <span class="text-neutral-500">{locale.t("settings.gpu.temp")}</span>
              <span class="font-medium {tempColor(gpu.temperature)}">{gpu.temperature}°C</span>
            </div>
            <div class="flex items-center gap-1.5">
              <span class="text-neutral-500">{locale.t("settings.gpu.power")}</span>
              <span class="text-neutral-200 font-medium">{gpu.power_draw_w}W</span>
            </div>
            {#if gpu.worker?.label}
              <div class="flex items-center gap-1.5 ml-auto">
                <span class="text-neutral-500">{locale.t("settings.gpu.worker")}</span>
                <span class="text-neutral-300">{locale.t("settings.gpu.worker_label", { label: gpu.worker.label, port: String(gpu.worker.port) })}</span>
              </div>
            {/if}
          {/if}
        </div>
      </div>
    {/each}
  </div>
  <p class="text-[10px] text-neutral-600 mt-2">{locale.t("settings.gpu.auto_refresh")}</p>
{/if}
