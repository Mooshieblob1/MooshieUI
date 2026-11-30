<script lang="ts">
  import { tagger } from "../../stores/tagger.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import type { InterrogatorModelStatus } from "../../types/index.js";

  interface Props {
    onOpenSettings?: () => void;
  }

  let { onOpenSettings }: Props = $props();

  const GROUP_ORDER = ["wdtagger", "animetimm", "camie", "oppaioracle", "custom"] as const;

  const taggerModels = $derived(tagger.models.filter((m) => !m.is_artist_detector));
  const kaloscopeModel = $derived(tagger.models.find((m) => m.is_artist_detector));

  const availableGroups = $derived.by(() => {
    const present = new Set(taggerModels.map((m) => m.group));
    return GROUP_ORDER.filter((g) => present.has(g));
  });

  let activeGroup = $state<string>("wdtagger");

  $effect(() => {
    const active = tagger.activeModel;
    if (active && !active.is_artist_detector && active.group) {
      activeGroup = active.group;
    }
  });

  const groupModels = $derived(taggerModels.filter((m) => m.group === activeGroup));

  function groupLabel(group: string): string {
    return locale.t(`tagger.groups.${group}`);
  }

  function runtimeBadge(m: InterrogatorModelStatus): string {
    if (m.is_custom) return locale.t("tagger.runtime_custom");
    if (m.requires_python) return locale.t("tagger.runtime_pytorch");
    return locale.t("tagger.runtime_onnx");
  }

  const showPythonAlert = $derived(
    !!tagger.activeModel?.requires_python &&
      !!tagger.pythonStatus &&
      (!tagger.pythonStatus.python_available || !tagger.pythonStatus.has_timm),
  );

  const dlPercent = $derived(
    tagger.downloadProgress && tagger.downloadProgress.total > 0
      ? Math.round((tagger.downloadProgress.downloaded / tagger.downloadProgress.total) * 100)
      : 0,
  );
</script>

<div class="space-y-3">
  <div class="flex items-center justify-between gap-2">
    <span class="text-xs font-semibold uppercase tracking-wider text-neutral-400">
      {locale.t("tagger.model_section")}
    </span>
    {#if tagger.activeModel?.license_note}
      <span
        class="inline-flex items-center gap-1 rounded-full border border-amber-600/50 bg-amber-500/10 px-2 py-0.5 text-[10px] font-medium text-amber-300"
        title={tagger.activeModel.license_note}
      >
        {locale.t("tagger.license_edu")}
      </span>
    {/if}
  </div>

  <!-- Group tabs -->
  <div class="flex flex-wrap gap-1 rounded-xl border border-neutral-800 bg-neutral-950/70 p-1">
    {#each availableGroups as group (group)}
      <button
        type="button"
        onclick={() => { activeGroup = group; }}
        class="flex-1 min-w-[4.5rem] rounded-lg px-2 py-1.5 text-[11px] font-medium transition-colors cursor-pointer {activeGroup === group
          ? 'bg-indigo-600 text-white shadow-sm'
          : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200'}"
      >
        {groupLabel(group)}
      </button>
    {/each}
  </div>

  <!-- Models inside active group -->
  <div class="space-y-1.5 max-h-60 overflow-y-auto pr-0.5">
    {#each groupModels as m (m.id)}
      {@const selected = m.id === tagger.modelId}
      {@const downloadingThis = tagger.downloadingModelId === m.id}
      <div
        class="flex items-center gap-2 rounded-xl border px-2.5 py-2 transition-colors {selected
          ? 'border-indigo-500/70 bg-indigo-500/10'
          : 'border-neutral-800 bg-neutral-950/50 hover:border-neutral-700'}"
      >
        <button
          type="button"
          onclick={() => tagger.selectModel(m.id)}
          class="flex-1 min-w-0 text-left cursor-pointer"
        >
          <div class="flex items-center gap-1.5 flex-wrap">
            <span class="text-xs font-medium text-neutral-100 truncate">{m.label}</span>
            {#if m.recommended}
              <span
                class="rounded bg-amber-500/15 px-1.5 py-0.25 text-[9px] font-semibold text-amber-300"
                title={locale.t("tagger.recommended")}
              >{locale.t("tagger.recommended_short")}</span>
            {/if}
            <span
              class="rounded px-1.5 py-0.25 text-[9px] font-medium {m.requires_python
                ? 'bg-emerald-500/15 text-emerald-300'
                : 'bg-sky-500/15 text-sky-300'}"
            >{runtimeBadge(m)}</span>
            <InfoTip text={m.license_note ? `${m.description} (${m.license_note})` : m.description} />
          </div>
          <div class="mt-0.5 flex items-center gap-2 text-[10px] text-neutral-500">
            {#if !m.is_custom && m.size_bytes > 0}
              <span>{locale.formatBytes(m.size_bytes)}</span>
            {/if}
            <span>{m.input_size > 0 ? `${m.input_size}px` : ""}</span>
            {#if m.downloaded}
              <span class="text-emerald-400">{locale.t("tagger.ready")}</span>
            {:else}
              <span class="text-neutral-500">{locale.t("tagger.not_downloaded")}</span>
            {/if}
          </div>
        </button>

        {#if !m.is_custom}
          {#if downloadingThis}
            <span class="shrink-0 text-[10px] font-medium text-indigo-300 px-1.5">
              {dlPercent > 0 ? `${dlPercent}%` : "..."}
            </span>
          {:else if m.downloaded}
            <button
              type="button"
              onclick={() => void tagger.deleteModel(m.id)}
              disabled={tagger.busy || !!tagger.downloadingModelId}
              title={locale.t("settings.interrogator.delete")}
              aria-label={locale.t("settings.interrogator.delete")}
              class="shrink-0 rounded-lg border border-red-900/50 p-1.5 text-red-400 hover:bg-red-950/40 disabled:opacity-40 cursor-pointer transition-colors"
            >
              <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>
            </button>
          {:else}
            <button
              type="button"
              onclick={() => void tagger.downloadModel(m.id)}
              disabled={tagger.busy || !!tagger.downloadingModelId}
              title={locale.t("tagger.download_model")}
              aria-label={locale.t("tagger.download_model")}
              class="shrink-0 rounded-lg border border-neutral-700 p-1.5 text-neutral-300 hover:border-indigo-500/60 hover:text-indigo-300 disabled:opacity-40 cursor-pointer transition-colors"
            >
              <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>
            </button>
          {/if}
        {/if}
      </div>
    {/each}
  </div>

  <!-- Active Python runtime notice -->
  {#if showPythonAlert}
    <div class="rounded-xl border border-amber-700/50 bg-amber-500/10 p-2.5 text-xs text-amber-200 flex items-center justify-between gap-2">
      {#if !tagger.pythonStatus?.python_available}
        <span class="truncate">{locale.t("tagger.python_venv_missing")}</span>
        {#if onOpenSettings}
          <button
            type="button"
            onclick={onOpenSettings}
            class="shrink-0 rounded-lg bg-amber-600/80 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-amber-500 cursor-pointer"
          >{locale.t("nav.settings")}</button>
        {/if}
      {:else if !tagger.pythonStatus?.has_timm}
        <span class="truncate">{locale.t("tagger.timm_missing")}</span>
        <button
          type="button"
          onclick={() => void tagger.installTimm()}
          disabled={tagger.installingTimm}
          class="shrink-0 rounded-lg bg-amber-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-amber-500 disabled:opacity-50 cursor-pointer"
        >{tagger.installingTimm ? locale.t("tagger.installing_timm") : locale.t("tagger.install_timm")}</button>
      {/if}
    </div>
  {:else if tagger.activeModel?.requires_python && tagger.pythonStatus?.python_available}
    <div class="flex items-center justify-between px-1 text-[10px] text-neutral-500">
      <span>{locale.t("tagger.python_runtime_label")}</span>
      <span class={tagger.pythonStatus.has_gpu ? "text-emerald-400" : "text-neutral-400"}>
        {tagger.pythonStatus.has_gpu ? locale.t("tagger.python_gpu_ready") : locale.t("tagger.python_cpu_mode")}
      </span>
    </div>
  {/if}

  <!-- Kaloscope download indicator row -->
  {#if kaloscopeModel}
    <div class="flex items-center justify-between gap-2 rounded-xl border border-neutral-800/80 bg-neutral-950/40 px-2.5 py-1.5 text-[11px]">
      <div class="flex items-center gap-1.5 min-w-0">
        <span class="text-purple-300 font-medium truncate">{kaloscopeModel.label}</span>
        <span class="text-neutral-500 shrink-0">{locale.formatBytes(kaloscopeModel.size_bytes)}</span>
      </div>
      {#if kaloscopeModel.downloaded}
        <button
          type="button"
          onclick={() => void tagger.deleteModel(kaloscopeModel.id)}
          disabled={tagger.busy}
          class="text-[10px] text-red-400 hover:text-red-300 cursor-pointer"
        >{locale.t("settings.interrogator.delete")}</button>
      {:else}
        <button
          type="button"
          onclick={() => void tagger.downloadModel(kaloscopeModel.id)}
          disabled={tagger.busy || !!tagger.downloadingModelId}
          class="text-[10px] text-indigo-400 hover:text-indigo-300 cursor-pointer"
        >{tagger.downloadingModelId === kaloscopeModel.id ? "..." : locale.t("tagger.download_model")}</button>
      {/if}
    </div>
  {/if}
</div>
