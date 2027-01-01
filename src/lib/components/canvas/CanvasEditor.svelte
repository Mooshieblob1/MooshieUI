<script lang="ts">
  import { onMount } from "svelte";
  import { canvas } from "../../stores/canvas.svelte.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { progress } from "../../stores/progress.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { downloadModel } from "../../utils/api.js";
  import { ipcListen } from "../../utils/ipc.js";
  import { SAM3_MODEL_SPEC, hasSam3Checkpoint } from "../../utils/sam3.js";
  import { formatRecoveryAge } from "../../utils/workspaceRecovery.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import CanvasToolbar from "./CanvasToolbar.svelte";
  import CanvasStage from "./CanvasStage.svelte";
  import CanvasStatusBar from "./CanvasStatusBar.svelte";
  import CanvasStagingStrip from "./staging/CanvasStagingStrip.svelte";

  interface Props {
    showInpaintPreviewOverlay?: boolean;
  }

  let { showInpaintPreviewOverlay = true }: Props = $props();

  let stageRef: CanvasStage | undefined = $state();
  let hasDrawnSinceMount = $state(false);
  let downloadingSam3 = $state(false);
  let sam3DlBytes = $state(0);
  let sam3DlTotal = $state(0);
  const sam3Installed = $derived(hasSam3Checkpoint(models.checkpoints));
  const sam3PosCount = $derived(canvas.sam3Points.filter((p) => p.positive).length);
  const sam3NegCount = $derived(canvas.sam3Points.filter((p) => !p.positive).length);
  const sam3CanDetect = $derived(
    sam3Installed &&
      !canvas.sam3Running &&
      (canvas.sam3Points.length > 0 || canvas.sam3TextPrompt.trim().length > 0),
  );

  onMount(() => {
    // Initialize canvas with generation dimensions if not already set
    if (canvas.layers.length === 0) {
      canvas.initCanvas(generation.width, generation.height);
    }
    if (!canvas.recoverableDraft && !canvas.pendingRecoveryRestore) {
      void canvas.refreshRecoverableDraft();
    }

    let unlistenDl: (() => void) | null = null;
    void ipcListen("download:progress", (event: any) => {
      const data = event.payload as {
        filename: string;
        downloaded: number;
        total: number;
        done: boolean;
      };
      if (data.filename !== SAM3_MODEL_SPEC.filename) return;
      if (data.done) {
        sam3DlBytes = 0;
        sam3DlTotal = 0;
      } else {
        sam3DlBytes = data.downloaded;
        sam3DlTotal = data.total;
      }
    }).then((fn) => {
      unlistenDl = fn;
    });

    return () => {
      unlistenDl?.();
    };
  });

  async function handleDownloadSam3() {
    downloadingSam3 = true;
    canvas.sam3Error = null;
    try {
      await downloadModel(
        SAM3_MODEL_SPEC.url,
        SAM3_MODEL_SPEC.category,
        SAM3_MODEL_SPEC.filename,
        SAM3_MODEL_SPEC.sha256,
      );
      await models.refresh();
    } catch (e) {
      canvas.sam3Error = e instanceof Error ? e.message : String(e);
    } finally {
      downloadingSam3 = false;
    }
  }

  $effect(() => {
    if (!canvas.isCanvasMode || canvas.pendingRecoveryRestore) return;

    const width = generation.width;
    const height = generation.height;

    if (canvas.layers.length === 0) {
      canvas.initCanvas(width, height);
      return;
    }

    if (canvas.canvasWidth !== width || canvas.canvasHeight !== height) {
      canvas.initCanvas(width, height);
    }
  });

  $effect(() => {
    if (canvas.pendingRecoveryRestore && stageRef) {
      void stageRef.restoreFromRecovery();
    }
  });

  // Expose export functions for generation integration
  export function getRasterComposite(): HTMLCanvasElement | null {
    return stageRef?.getRasterComposite() ?? null;
  }

  export function getMaskCanvas(): HTMLCanvasElement | null {
    return stageRef?.getMaskCanvas() ?? null;
  }
</script>

<div class="flex flex-col h-full rounded-xl border border-neutral-800 overflow-hidden">
  <CanvasToolbar />
  {#if canvas.recoverableDraft && !canvas.pendingRecoveryRestore && !hasDrawnSinceMount}
    {@const draftAge = formatRecoveryAge(canvas.recoverableDraft.savedAt)}
    {@const draftAgeText = draftAge.unit === "just_now" ? locale.t("recovery.age_just_now") : locale.t(`recovery.age_${draftAge.unit}`, { count: String(draftAge.count) })}
    <div class="flex items-center justify-between gap-2 px-3 py-1.5 bg-neutral-900/95 border-b border-neutral-800 text-xs">
      <span class="text-neutral-200 truncate tabular-nums">
        {locale.t("recovery.canvas_found", {
          age: draftAgeText,
          dims: `${canvas.recoverableDraft.canvasWidth}x${canvas.recoverableDraft.canvasHeight}`,
        })}
      </span>
      <div class="flex items-center gap-1.5 shrink-0">
        <button
          type="button"
          class="px-2.5 py-0.5 rounded bg-indigo-600 hover:bg-indigo-500 text-white text-[11px] font-medium transition-colors"
          onclick={() => void stageRef?.restoreFromRecovery()}
        >
          {locale.t("recovery.restore")}
        </button>
        <button
          type="button"
          class="px-2 py-0.5 rounded text-neutral-400 hover:text-neutral-200 text-[11px] transition-colors"
          onclick={() => void canvas.dismissRecoverableDraft()}
        >
          {locale.t("recovery.dismiss")}
        </button>
      </div>
    </div>
  {/if}
  {#if canvas.activeTool === "sam3"}
    <div class="flex flex-wrap items-center gap-2 px-3 py-1.5 bg-neutral-900/95 border-b border-neutral-800 text-xs">
      <span class="font-medium text-sky-300 flex items-center gap-1">
        {locale.t("canvas.sam3.tool")}
        <InfoTip text={locale.t("canvas.sam3.tip")} />
      </span>

      {#if !sam3Installed}
        <div class="flex items-center gap-2 rounded-md border border-amber-700/60 bg-amber-950/40 px-2.5 py-1 text-[11px] text-amber-200">
          <span>{locale.t("canvas.sam3.model_missing")}</span>
          <button
            type="button"
            disabled={downloadingSam3}
            onclick={handleDownloadSam3}
            class="px-2 py-0.5 rounded bg-amber-600 hover:bg-amber-500 text-white font-medium transition-colors disabled:opacity-50"
          >
            {downloadingSam3
              ? sam3DlTotal > 0
                ? `${Math.round((sam3DlBytes / sam3DlTotal) * 100)}%`
                : locale.t("canvas.sam3.downloading")
              : locale.t("canvas.sam3.download_button", { size: SAM3_MODEL_SPEC.size })}
          </button>
        </div>
      {:else}
        <input
          type="text"
          bind:value={canvas.sam3TextPrompt}
          onkeydown={(e) => {
            if (e.key === "Enter" && sam3CanDetect) {
              e.preventDefault();
              void canvas.runSam3();
            }
          }}
          placeholder={locale.t("canvas.sam3.prompt_placeholder")}
          class="w-44 px-2 py-1 rounded bg-neutral-800 border border-neutral-700 text-xs text-neutral-100 placeholder:text-neutral-500 focus:outline-none focus:border-sky-500"
        />

        <label class="flex items-center gap-1.5 text-[11px] text-neutral-400">
          <span>{locale.t("canvas.sam3.threshold")}</span>
          <input
            type="range"
            bind:value={canvas.sam3Threshold}
            min="0.1"
            max="0.95"
            step="0.05"
            onchange={() => {
              if (canvas.sam3Points.length > 0 || canvas.sam3TextPrompt.trim()) {
                void canvas.runSam3();
              }
            }}
            class="w-20 accent-sky-400"
          />
          <span class="tabular-nums text-neutral-300 w-7">{canvas.sam3Threshold.toFixed(2)}</span>
        </label>

        {#if canvas.sam3Points.length > 0}
          <span class="text-[11px] tabular-nums text-neutral-400">
            <span class="text-emerald-400">+{sam3PosCount}</span>
            /
            <span class="text-red-400">-{sam3NegCount}</span>
          </span>
        {/if}

        <button
          type="button"
          disabled={!sam3CanDetect}
          onclick={() => canvas.runSam3()}
          class="px-2 py-1 rounded border border-neutral-700 bg-neutral-800 hover:border-sky-500 hover:text-sky-300 text-neutral-200 text-[11px] transition-colors disabled:opacity-40"
        >
          {#if canvas.sam3Running}
            {locale.t("canvas.sam3.detecting")}
          {:else}
            {locale.t("canvas.sam3.detect")}
          {/if}
        </button>

        <button
          type="button"
          disabled={!canvas.sam3MaskBase64 || canvas.sam3Running}
          onclick={() => canvas.applySam3ToMask()}
          class="px-2.5 py-1 rounded bg-indigo-600 hover:bg-indigo-500 text-white text-[11px] font-medium transition-colors disabled:opacity-40"
        >
          {locale.t("canvas.sam3.apply_to_mask")}
        </button>

        <button
          type="button"
          disabled={!canvas.sam3MaskBase64}
          onclick={() => canvas.toggleSam3Invert()}
          class="px-2 py-1 rounded border text-[11px] transition-colors disabled:opacity-40 {canvas.sam3Inverted
            ? 'border-sky-500 bg-sky-500/20 text-sky-200'
            : 'border-neutral-700 text-neutral-300 hover:border-neutral-500'}"
        >
          {locale.t("canvas.sam3.invert")}
        </button>

        <button
          type="button"
          disabled={canvas.sam3Points.length === 0 && !canvas.sam3MaskBase64 && !canvas.sam3TextPrompt}
          onclick={() => canvas.clearSam3()}
          class="px-2 py-1 rounded border border-neutral-700 text-neutral-400 hover:text-neutral-200 hover:border-neutral-500 text-[11px] transition-colors disabled:opacity-40"
        >
          {locale.t("canvas.sam3.clear_points")}
        </button>
      {/if}

      {#if canvas.sam3Error}
        <span class="text-[11px] text-red-400 truncate max-w-xs" title={canvas.sam3Error}>
          {canvas.sam3Error}
        </span>
      {/if}
    </div>
  {/if}
  <div class="flex-1 min-h-0 relative">
    <CanvasStage bind:this={stageRef} onUserEdit={() => (hasDrawnSinceMount = true)} />

    {#if showInpaintPreviewOverlay && generation.mode === "inpainting" && progress.isGenerating}
      <div class="absolute inset-0 z-20 pointer-events-none">
        <div class="absolute inset-0 bg-black/15"></div>

        <div class="absolute right-4 top-4 w-full max-w-md rounded-xl border border-neutral-700/80 bg-neutral-950/88 shadow-2xl backdrop-blur-sm overflow-hidden">
          <div class="px-4 py-3 border-b border-neutral-800 flex items-center justify-between gap-3">
            <div class="text-sm font-medium text-neutral-100">{locale.t('canvas.inpainting_preview')}</div>
            <div class="text-xs text-neutral-400 text-right">{progress.phaseLabel || locale.t("progress.generating")}</div>
          </div>

          <div class="p-3">
            <div class="aspect-video rounded-lg border border-neutral-800 bg-neutral-900 flex items-center justify-center overflow-hidden">
              {#if progress.previewImage}
                <img
                  src={progress.previewImage}
                  alt={locale.t("canvas.inpaint_preview_alt")}
                  class="w-full h-full object-contain"
                />
              {:else}
                <div class="flex flex-col items-center gap-2 text-neutral-400">
                  <div class="w-5 h-5 border-2 border-indigo-500 border-t-transparent rounded-full animate-spin"></div>
                  <span class="text-xs">{locale.t('canvas.waiting_preview')}</span>
                </div>
              {/if}
            </div>

            <div class="mt-3">
              <div class="h-2 rounded-full bg-neutral-800 overflow-hidden">
                <div
                  class="h-full bg-indigo-500 transition-[width] duration-200"
                  style="width: {Math.max(2, progress.percentage)}%"
                ></div>
              </div>
              <div class="mt-1 text-[11px] text-neutral-500 text-right">
                {progress.currentStep} / {progress.totalSteps || "?"} {locale.t("progress.steps_suffix")}
              </div>
            </div>
          </div>
        </div>
      </div>
    {/if}

    {#if canvas.canApplyInpaintResult && !progress.isGenerating}
      <div class="absolute inset-x-0 bottom-4 z-20 flex justify-center px-4 pointer-events-none">
        <div class="pointer-events-auto flex items-center gap-3 rounded-full border border-neutral-700/80 bg-neutral-950/90 py-1.5 pl-4 pr-1.5 shadow-2xl backdrop-blur-sm">
          <span class="text-xs text-neutral-300">{locale.t('canvas.inpaint_result_ready')}</span>
          <button
            onclick={() => canvas.applyInpaintResult()}
            class="text-xs font-medium px-4 py-1.5 rounded-full border border-emerald-500 bg-emerald-600/25 text-emerald-100 hover:border-emerald-400 hover:bg-emerald-600/40"
            title={locale.t('canvas.apply_inpaint_title')}
          >
            {locale.t('canvas.accept')}
          </button>
        </div>
      </div>
    {/if}
  </div>
  <CanvasStagingStrip />
  <CanvasStatusBar />
</div>
