<script lang="ts">
  import { generation } from "../../stores/generation.svelte.js";
  import { canvas } from "../../stores/canvas.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { portal } from "../../utils/portal.js";
  import { scrollCapture } from "../../utils/scrollCapture.js";
  import { submitGeneration } from "../../utils/generationSubmit.js";
  import { buildParamsWithActiveRecipes } from "../../utils/recipeGenerateApply.js";
  import { estimateCurrentNovelAiCost } from "../../utils/novelaiCurrentCost.js";
  import {
    NOVELAI_HIGH_ANLAS_CONFIRM_THRESHOLD,
    novelAiUpscaleCost,
  } from "../../utils/novelaiCost.js";
  import { UPSCALE_FACTOR } from "../../utils/novelaiEnhance.js";
  import {
    clampOutpaintFeather,
    clampOutpaintPadding,
    computeOutpaintDimensions,
    computeOutpaintPaddingForAspect,
    OUTPAINT_MAX_FEATHER,
    OUTPAINT_MAX_PAD,
  } from "../../utils/outpaintCanvas.js";
  import {
    fitNovelAiInfillDimensions,
    maxNovelAiResolutionForAspect,
    NOVELAI_MAX_PIXELS,
  } from "../../utils/novelaiModels.js";
  import EditableValue from "../ui/EditableValue.svelte";
  import InfoTip from "../ui/InfoTip.svelte";

  interface Props {
    imagePreviewUrl: string | null;
    imageAspect: { w: number; h: number } | null;
  }

  let { imagePreviewUrl, imageAspect }: Props = $props();

  const resolvedPreviewUrl = $derived(imagePreviewUrl ?? canvas.referenceImageUrl);
  const srcWidth = $derived(imageAspect?.w ?? generation.width);
  const srcHeight = $derived(imageAspect?.h ?? generation.height);

  const ASPECT_PRESETS: ReadonlyArray<{ label: string; w: number; h: number }> = [
    { label: "21:9", w: 21, h: 9 },
    { label: "16:9", w: 16, h: 9 },
    { label: "3:2", w: 3, h: 2 },
    { label: "4:3", w: 4, h: 3 },
    { label: "1:1", w: 1, h: 1 },
    { label: "3:4", w: 3, h: 4 },
    { label: "2:3", w: 2, h: 3 },
    { label: "9:16", w: 9, h: 16 },
  ];

  let targetWInput = $state("3440");
  let targetHInput = $state("1440");
  let confirmUpscaleOpen = $state(false);
  let submittingUpscale = $state(false);
  let upscaleErrorMsg = $state<string | null>(null);

  $effect(() => {
    if (generation.isNovelAi && novelai.apiKeyConfigured) {
      void novelai.ensureSubscription();
    }
  });

  const geom = $derived(
    computeOutpaintDimensions(srcWidth, srcHeight, {
      top: generation.outpaintTop,
      bottom: generation.outpaintBottom,
      left: generation.outpaintLeft,
      right: generation.outpaintRight,
      feather: generation.outpaintFeather,
    }),
  );

  const naiMaxRes = $derived(generation.novelaiSettings.outpaint_max_resolution);
  const naiRequestDims = $derived(
    generation.isNovelAi
      ? naiMaxRes
        ? maxNovelAiResolutionForAspect(geom.width, geom.height)
        : fitNovelAiInfillDimensions(geom.width, geom.height)
      : null,
  );
  const naiRequestScaled = $derived(
    naiRequestDims !== null &&
      (naiMaxRes || naiRequestDims.width !== geom.width || naiRequestDims.height !== geom.height),
  );

  // Batch of 1: the chained /ai/upscale pass adds its 2x step cost on top of
  // a single outpaint infill request.
  const upscaleGenCost = $derived(
    generation.isNovelAi && naiRequestDims
      ? (estimateCurrentNovelAiCost(1, false, naiRequestDims, false) ?? 0)
      : 0,
  );
  const upscaleStepCost = $derived(
    generation.isNovelAi && naiRequestDims
      ? novelAiUpscaleCost(naiRequestDims.width, naiRequestDims.height)
      : 0,
  );
  const upscaleTotalCost = $derived(upscaleGenCost + upscaleStepCost);
  const upscaleOutW = $derived(naiRequestDims ? naiRequestDims.width * UPSCALE_FACTOR : 0);
  const upscaleOutH = $derived(naiRequestDims ? naiRequestDims.height * UPSCALE_FACTOR : 0);
  const needsHighCostConfirm = $derived(
    upscaleTotalCost > NOVELAI_HIGH_ANLAS_CONFIRM_THRESHOLD,
  );

  // Percentage placement of the original image inside the expanded canvas preview
  const srcLeftPct = $derived((geom.srcX / geom.width) * 100);
  const srcTopPct = $derived((geom.srcY / geom.height) * 100);
  const srcWidthPct = $derived((geom.srcWidth / geom.width) * 100);
  const srcHeightPct = $derived((geom.srcHeight / geom.height) * 100);

  function setSide(side: "top" | "bottom" | "left" | "right", val: number) {
    const clamped = clampOutpaintPadding(val);
    if (side === "top") generation.outpaintTop = clamped;
    else if (side === "bottom") generation.outpaintBottom = clamped;
    else if (side === "left") generation.outpaintLeft = clamped;
    else generation.outpaintRight = clamped;
  }

  function nudgeSide(side: "top" | "bottom" | "left" | "right", delta: number) {
    const current =
      side === "top"
        ? generation.outpaintTop
        : side === "bottom"
          ? generation.outpaintBottom
          : side === "left"
            ? generation.outpaintLeft
            : generation.outpaintRight;
    setSide(side, current + delta);
  }

  function applyPreset(top: number, bottom: number, left: number, right: number) {
    generation.outpaintTop = top;
    generation.outpaintBottom = bottom;
    generation.outpaintLeft = left;
    generation.outpaintRight = right;
  }

  function applyTargetAspect(w: number, h: number, autoEnableMaxRes: boolean) {
    const pad = computeOutpaintPaddingForAspect(srcWidth, srcHeight, w, h);
    applyPreset(pad.top, pad.bottom, pad.left, pad.right);
    if (generation.isNovelAi && autoEnableMaxRes) {
      generation.updateNovelAiSettings({ outpaint_max_resolution: true });
    }
    return pad;
  }

  function applyTargetInputs() {
    const w = Number.parseFloat(targetWInput);
    const h = Number.parseFloat(targetHInput);
    if (!Number.isFinite(w) || !Number.isFinite(h) || w <= 0 || h <= 0) return;
    applyTargetAspect(w, h, w * h > NOVELAI_MAX_PIXELS);
  }

  function onTargetChip(w: number, h: number) {
    const pad = applyTargetAspect(w, h, true);
    targetWInput = String(srcWidth + pad.left + pad.right);
    targetHInput = String(srcHeight + pad.top + pad.bottom);
  }

  function onTargetKeydown(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      applyTargetInputs();
    }
  }

  function handleUpscaleButtonClick() {
    if (!generation.inputImage || !geom.hasPadding || submittingUpscale) return;
    upscaleErrorMsg = null;
    if (needsHighCostConfirm) {
      confirmUpscaleOpen = true;
      return;
    }
    void runOutpaintAndUpscale();
  }

  async function runOutpaintAndUpscale() {
    if (!generation.inputImage || !geom.hasPadding || submittingUpscale) return;
    confirmUpscaleOpen = false;
    submittingUpscale = true;
    upscaleErrorMsg = null;
    try {
      generation.saveCurrentPromptToHistory();
      const params = await buildParamsWithActiveRecipes();
      params.batch_size = 1;
      params.upscale_enabled = false;
      if (params.novelai) {
        params.novelai.local_post_process = false;
        params.novelai.outpaint_upscale_2x = true;
      }
      await submitGeneration(params);
      generation.saveSettings();
    } catch (e) {
      console.error("Outpaint + 2x upscale submission failed:", e);
      upscaleErrorMsg = e instanceof Error ? e.message : String(e);
    } finally {
      submittingUpscale = false;
    }
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (confirmUpscaleOpen && e.key === "Escape") {
      e.preventDefault();
      confirmUpscaleOpen = false;
    }
  }}
/>

<div class="space-y-2.5 pt-1">
  <!-- Target Aspect / Size -->
  <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-2 space-y-1.5">
    <div class="flex items-center justify-between gap-2">
      <span class="text-xs font-medium text-neutral-300 flex items-center">
        {locale.t("generation.outpaint.target_aspect")}
        <InfoTip text={locale.t("generation.outpaint.target_aspect_tip")} />
      </span>
      <div class="flex items-center gap-1">
        <input
          type="text"
          inputmode="numeric"
          aria-label={locale.t("generation.dimensions.width")}
          bind:value={targetWInput}
          onkeydown={onTargetKeydown}
          class="w-14 h-6 px-1 rounded bg-neutral-900 border border-neutral-700 text-[11px] text-neutral-200 text-center tabular-nums focus:outline-none focus:border-indigo-500"
        />
        <span class="text-[11px] text-neutral-500">&times;</span>
        <input
          type="text"
          inputmode="numeric"
          aria-label={locale.t("generation.dimensions.height")}
          bind:value={targetHInput}
          onkeydown={onTargetKeydown}
          class="w-14 h-6 px-1 rounded bg-neutral-900 border border-neutral-700 text-[11px] text-neutral-200 text-center tabular-nums focus:outline-none focus:border-indigo-500"
        />
        <button
          type="button"
          onclick={applyTargetInputs}
          class="px-2 h-6 rounded bg-indigo-600/80 hover:bg-indigo-600 text-[11px] font-medium text-white transition-colors"
        >
          {locale.t("generation.outpaint.apply_target")}
        </button>
      </div>
    </div>
    <div class="flex flex-wrap gap-1">
      {#each ASPECT_PRESETS as chip (chip.label)}
        <button
          type="button"
          onclick={() => onTargetChip(chip.w, chip.h)}
          class="px-1.5 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500/60 hover:text-indigo-200 transition-colors"
        >
          {chip.label}
        </button>
      {/each}
    </div>
  </div>

  <div class="flex items-center justify-between gap-2">
    <span class="text-xs font-medium text-neutral-300 flex items-center">
      {locale.t("generation.outpaint.directions")}
      <InfoTip text={locale.t("generation.outpaint.directions_tip")} />
    </span>
    <div class="flex items-center gap-1">
      <button
        type="button"
        onclick={() => applyPreset(0, 0, 256, 256)}
        class="px-1.5 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500/60 hover:text-indigo-200 transition-colors"
      >
        {locale.t("generation.outpaint.preset_sides")}
      </button>
      <button
        type="button"
        onclick={() => applyPreset(256, 256, 0, 0)}
        class="px-1.5 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500/60 hover:text-indigo-200 transition-colors"
      >
        {locale.t("generation.outpaint.preset_vertical")}
      </button>
      <button
        type="button"
        onclick={() => applyPreset(256, 256, 256, 256)}
        class="px-1.5 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500/60 hover:text-indigo-200 transition-colors"
      >
        {locale.t("generation.outpaint.preset_all")}
      </button>
      <button
        type="button"
        onclick={() => applyPreset(0, 0, 0, 0)}
        class="px-1.5 py-0.5 text-[10px] rounded border border-neutral-800 text-neutral-400 hover:border-neutral-600 hover:text-neutral-200 transition-colors"
      >
        {locale.t("generation.outpaint.preset_reset")}
      </button>
    </div>
  </div>

  <!-- Directional pad layout: Top / Left + Live Preview + Right / Bottom -->
  <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-2.5 space-y-2">
    <!-- Top -->
    <div class="flex items-center justify-center gap-1.5">
      <span class="text-[11px] text-neutral-400 w-12 text-right">{locale.t("generation.outpaint.top")}</span>
      <button
        type="button"
        onclick={() => nudgeSide("top", -64)}
        class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
        aria-label="{locale.t('generation.outpaint.top')} -64"
      >-</button>
      <input
        type="number"
        min="0"
        max={OUTPAINT_MAX_PAD}
        step="8"
        value={generation.outpaintTop}
        oninput={(e) => setSide("top", Number((e.currentTarget as HTMLInputElement).value))}
        class="w-16 h-6 px-1.5 rounded bg-neutral-900 border border-neutral-700 text-xs text-neutral-200 text-center tabular-nums"
      />
      <button
        type="button"
        onclick={() => nudgeSide("top", 64)}
        class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
        aria-label="{locale.t('generation.outpaint.top')} +64"
      >+</button>
    </div>

    <!-- Left + Live Expanded Frame Preview + Right -->
    <div class="grid grid-cols-[1fr_minmax(110px,1.2fr)_1fr] items-center gap-2">
      <!-- Left -->
      <div class="flex flex-col items-center gap-1">
        <span class="text-[11px] text-neutral-400">{locale.t("generation.outpaint.left")}</span>
        <div class="flex items-center gap-1">
          <button
            type="button"
            onclick={() => nudgeSide("left", -64)}
            class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
            aria-label="{locale.t('generation.outpaint.left')} -64"
          >-</button>
          <input
            type="number"
            min="0"
            max={OUTPAINT_MAX_PAD}
            step="8"
            value={generation.outpaintLeft}
            oninput={(e) => setSide("left", Number((e.currentTarget as HTMLInputElement).value))}
            class="w-14 h-6 px-1 rounded bg-neutral-900 border border-neutral-700 text-xs text-neutral-200 text-center tabular-nums"
          />
          <button
            type="button"
            onclick={() => nudgeSide("left", 64)}
            class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
            aria-label="{locale.t('generation.outpaint.left')} +64"
          >+</button>
        </div>
      </div>

      <!-- Expanded frame preview -->
      <div class="flex flex-col items-center gap-1">
        <div
          class="relative w-full max-h-28 overflow-hidden rounded border border-indigo-500/40 bg-[#1a1a1f] bg-[conic-gradient(#26262e_90deg,#1a1a1f_90deg_180deg,#26262e_180deg_270deg,#1a1a1f_270deg)] bg-[length:12px_12px]"
          style="aspect-ratio: {geom.width} / {geom.height};"
        >
          <div
            class="absolute overflow-hidden border border-dashed border-amber-400/70 bg-neutral-900/80"
            style="left: {srcLeftPct}%; top: {srcTopPct}%; width: {srcWidthPct}%; height: {srcHeightPct}%;"
          >
            {#if resolvedPreviewUrl}
              <img
                src={resolvedPreviewUrl}
                alt={locale.t("generation.image.input")}
                class="w-full h-full object-fill"
              />
            {/if}
          </div>
        </div>
        <span class="text-[10px] text-neutral-400 tabular-nums">
          {srcWidth}&times;{srcHeight} &rarr; <span class="text-indigo-300 font-medium">{geom.width}&times;{geom.height}</span>
        </span>
        {#if naiRequestScaled && naiRequestDims}
          <span class="inline-flex items-center gap-0.5 text-[10px] text-amber-300/90 tabular-nums">
            {locale.t("generation.outpaint.novelai_request_size", {
              width: String(naiRequestDims.width),
              height: String(naiRequestDims.height),
            })}
            <InfoTip text={locale.t("generation.outpaint.novelai_request_size_tip")} />
          </span>
        {/if}
      </div>

      <!-- Right -->
      <div class="flex flex-col items-center gap-1">
        <span class="text-[11px] text-neutral-400">{locale.t("generation.outpaint.right")}</span>
        <div class="flex items-center gap-1">
          <button
            type="button"
            onclick={() => nudgeSide("right", -64)}
            class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
            aria-label="{locale.t('generation.outpaint.right')} -64"
          >-</button>
          <input
            type="number"
            min="0"
            max={OUTPAINT_MAX_PAD}
            step="8"
            value={generation.outpaintRight}
            oninput={(e) => setSide("right", Number((e.currentTarget as HTMLInputElement).value))}
            class="w-14 h-6 px-1 rounded bg-neutral-900 border border-neutral-700 text-xs text-neutral-200 text-center tabular-nums"
          />
          <button
            type="button"
            onclick={() => nudgeSide("right", 64)}
            class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
            aria-label="{locale.t('generation.outpaint.right')} +64"
          >+</button>
        </div>
      </div>
    </div>

    <!-- Bottom -->
    <div class="flex items-center justify-center gap-1.5">
      <span class="text-[11px] text-neutral-400 w-12 text-right">{locale.t("generation.outpaint.bottom")}</span>
      <button
        type="button"
        onclick={() => nudgeSide("bottom", -64)}
        class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
        aria-label="{locale.t('generation.outpaint.bottom')} -64"
      >-</button>
      <input
        type="number"
        min="0"
        max={OUTPAINT_MAX_PAD}
        step="8"
        value={generation.outpaintBottom}
        oninput={(e) => setSide("bottom", Number((e.currentTarget as HTMLInputElement).value))}
        class="w-16 h-6 px-1.5 rounded bg-neutral-900 border border-neutral-700 text-xs text-neutral-200 text-center tabular-nums"
      />
      <button
        type="button"
        onclick={() => nudgeSide("bottom", 64)}
        class="w-5 h-6 rounded bg-neutral-800 hover:bg-neutral-700 text-neutral-300 text-xs"
        aria-label="{locale.t('generation.outpaint.bottom')} +64"
      >+</button>
    </div>
  </div>

  <!-- Feather width -->
  <div use:scrollCapture>
    <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
      <span class="flex items-center">
        {locale.t("generation.outpaint.feather")}
        <InfoTip text={locale.t("generation.outpaint.feather_tip")} />
      </span>
      <EditableValue
        value={generation.outpaintFeather}
        min={0}
        max={OUTPAINT_MAX_FEATHER}
        step={4}
        decimals={0}
        onchange={(v) => (generation.outpaintFeather = clampOutpaintFeather(v))}
      />
    </label>
    <input
      type="range"
      bind:value={generation.outpaintFeather}
      min="0"
      max={OUTPAINT_MAX_FEATHER}
      step="4"
      class="w-full accent-indigo-500"
    />
  </div>

  {#if generation.isNovelAi}
    <div class="space-y-2 pt-1 border-t border-neutral-800/80">
      <label class="flex items-center gap-2 text-xs text-neutral-300 cursor-pointer">
        <input
          type="checkbox"
          class="accent-indigo-500"
          checked={naiMaxRes}
          onchange={(e) =>
            generation.updateNovelAiSettings({
              outpaint_max_resolution: e.currentTarget.checked,
            })}
        />
        <span>{locale.t("generation.outpaint.max_resolution")}</span>
        <InfoTip text={locale.t("generation.outpaint.max_resolution_tip")} />
      </label>

      {#if naiRequestDims}
        <button
          type="button"
          onclick={handleUpscaleButtonClick}
          disabled={!generation.inputImage || !geom.hasPadding || submittingUpscale}
          title={locale.t("generation.outpaint.upscale_button_tip")}
          class="w-full flex items-center justify-between gap-2 px-3 py-2 rounded-lg border text-xs font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed {needsHighCostConfirm
            ? 'border-amber-500/50 bg-amber-500/10 text-amber-200 hover:bg-amber-500/20'
            : 'border-indigo-500/50 bg-indigo-500/15 text-indigo-200 hover:bg-indigo-500/25'}"
        >
          <span class="flex items-center gap-1.5">
            <span>{locale.t("generation.outpaint.upscale_button")}</span>
            <span class="text-[10px] opacity-80 tabular-nums">{upscaleOutW}&times;{upscaleOutH}</span>
          </span>
          <span class="tabular-nums font-semibold">
            {locale.t("generation.outpaint.upscale_cost_breakdown", {
              gen: String(upscaleGenCost),
              upscale: String(upscaleStepCost),
            })}
          </span>
        </button>
      {/if}

      {#if upscaleErrorMsg}
        <div class="rounded-lg border border-red-500/40 bg-red-500/10 px-2.5 py-1.5 text-[11px] text-red-200">
          {upscaleErrorMsg}
        </div>
      {/if}
    </div>
  {/if}
</div>

{#if confirmUpscaleOpen && naiRequestDims}
  <div
    use:portal
    data-modal-open
    role="dialog"
    aria-modal="true"
    aria-labelledby="outpaint-upscale-confirm-title"
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4"
  >
    <div class="w-full max-w-sm rounded-xl border border-neutral-700 bg-neutral-900 p-4 shadow-2xl space-y-3">
      <h3 id="outpaint-upscale-confirm-title" class="text-sm font-semibold text-neutral-100">
        {locale.t("generation.outpaint.upscale_confirm_title")}
      </h3>
      <p class="text-xs text-neutral-300 leading-relaxed">
        {locale.t("generation.outpaint.upscale_confirm_body", {
          gen: String(upscaleGenCost),
          upscale: String(upscaleStepCost),
          total: String(upscaleTotalCost),
        })}
      </p>
      <div class="flex items-center justify-between rounded-lg border border-neutral-800 bg-neutral-950/70 px-3 py-2 text-xs text-neutral-300 tabular-nums">
        <span>{naiRequestDims.width}&times;{naiRequestDims.height} &rarr; {upscaleOutW}&times;{upscaleOutH}</span>
        {#if novelai.subscription}
          <span class="text-neutral-400">
            {locale.t("scene.cost.anlas_left", { anlas: String(novelai.anlas) })}
          </span>
        {/if}
      </div>
      <div class="flex items-center justify-end gap-2 pt-1">
        <button
          type="button"
          onclick={() => (confirmUpscaleOpen = false)}
          class="px-3 py-1.5 rounded-lg border border-neutral-700 text-xs text-neutral-300 hover:bg-neutral-800 transition-colors"
        >
          {locale.t("common.cancel")}
        </button>
        <button
          type="button"
          onclick={() => void runOutpaintAndUpscale()}
          class="px-3 py-1.5 rounded-lg bg-amber-500 hover:bg-amber-400 text-xs font-semibold text-neutral-950 transition-colors"
        >
          {locale.t("generation.outpaint.upscale_confirm_action")}
        </button>
      </div>
    </div>
  </div>
{/if}
