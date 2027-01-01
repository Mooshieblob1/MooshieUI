<script lang="ts">
  import { generation } from "../../stores/generation.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { savedCharacters } from "../../stores/savedCharacters.svelte.js";
  import { downloadModel } from "../../utils/api.js";
  import { ipcListen } from "../../utils/ipc.js";
  import { onMount } from "svelte";
  import InfoTip from "../ui/InfoTip.svelte";
  import EditableValue from "../ui/EditableValue.svelte";
  import Spinner from "../ui/Spinner.svelte";
  import { scrollCapture } from "../../utils/scrollCapture.js";
  import {
    recommendedUpscaleModels as recommendedModels,
    extractScaleFromModel,
    KANDINSKY_SR_REQUIRED_FILES,
    hasKandinskySrModels,
    hasKandinskySrUnet,
    hasKandinskySrVae,
  } from "../../utils/upscalers.js";
  import {
    describeActiveNovelAiDirectorReferences,
    formatActivePreciseRefTargets,
  } from "../../utils/characterPreciseRefLogic.js";
  import { estimateNovelAiCost } from "../../utils/novelaiCost.js";
  import {
    NOVELAI_MEDIUM_EFFORT,
    fitNovelAiInfillDimensions,
    maxNovelAiResolutionForAspect,
    naiV5Variant,
    novelAiActiveDirectorReferenceCount,
    novelAiEffortForcedByPreciseReference,
    novelAiReferenceLabelKey,
    novelAiUsesMediumEffort,
  } from "../../utils/novelaiModels.js";
  import {
    ENHANCE_NOISE_MAX,
    ENHANCE_NOISE_MIN,
    ENHANCE_STRENGTH_MAX,
    ENHANCE_STRENGTH_MIN,
    MAGNITUDE_MAX,
    MAGNITUDE_MIN,
    NOVELAI_ENHANCE_UPSCALE_METHOD,
    clampEnhanceNoise,
    clampEnhanceStrength,
    clampMagnitude,
    magnitudeToDenoise,
    resolveEnhanceDenoise,
    resolveEnhanceScaleOptions,
    snapDimension,
    type EnhanceScaleChoice,
  } from "../../utils/novelaiEnhance.js";

  let downloading = $state<string | null>(null);
  let downloadError = $state<string | null>(null);

  // SeedVR2 restoration model + VAE from the official Comfy-Org/SeedVR2 repo.
  // Filenames must match SEEDVR2_UNET_FILE / SEEDVR2_VAE_FILE in
  // src-tauri/src/templates/upscale.rs — the workflow loads them by name.
  const seedvr2Files = [
    {
      url: "https://huggingface.co/Comfy-Org/SeedVR2/resolve/main/diffusion_models/seedvr2_3b_int8_convrot.safetensors",
      category: "diffusion_models",
      filename: "seedvr2_3b_int8_convrot.safetensors",
    },
    {
      url: "https://huggingface.co/Comfy-Org/SeedVR2/resolve/main/vae/seedvr2_ema_vae_fp16.safetensors",
      category: "vae",
      filename: "seedvr2_ema_vae_fp16.safetensors",
    },
  ];

  // endsWith so a file nested in a subfolder (models list uses relative paths)
  // still counts as installed.
  const seedvr2Installed = $derived(
    models.diffusionModels.some((m) => m.endsWith(seedvr2Files[0].filename)) &&
      models.vaes.some((m) => m.endsWith(seedvr2Files[1].filename))
  );

  async function downloadSeedvr2() {
    downloadError = null;
    try {
      for (const f of seedvr2Files) {
        downloading = f.filename;
        await downloadModel(f.url, f.category, f.filename);
      }
      await models.refresh();
    } catch (e) {
      downloadError = `Download failed: ${e}`;
    } finally {
      downloading = null;
    }
  }

  const kandinskySrInstalled = $derived(
    hasKandinskySrModels(models.diffusionModels, models.vaes)
  );

  async function downloadKandinskySr() {
    downloadError = null;
    try {
      const missing = KANDINSKY_SR_REQUIRED_FILES.filter((f) =>
        f.category === "diffusion_models"
          ? !hasKandinskySrUnet(models.diffusionModels)
          : !hasKandinskySrVae(models.vaes)
      );
      for (const f of missing) {
        downloading = f.filename;
        await downloadModel(f.url, f.category, f.filename, undefined, f.sha256);
      }
      await models.refresh();
    } catch (e) {
      downloadError = `Download failed: ${e}`;
    } finally {
      downloading = null;
    }
  }

  // Download progress tracking
  let dlBytes = $state(0);
  let dlTotal = $state(0);

  const dlPercent = $derived(dlTotal > 0 ? Math.round((dlBytes / dlTotal) * 100) : 0);

  // Native scale of the selected model upscaler (e.g. 4 for RealESRGAN_x4plus).
  // Falls back to 4 for unrecognized filenames so the target-scale cap still works.
  const modelNativeScale = $derived(
    generation.upscaleModel ? (extractScaleFromModel(generation.upscaleModel) ?? 4) : 4
  );
  const localRefinerForcedTiling = $derived(
    generation.isNovelAi ? generation.novelaiSettings.local_use_split_model : generation.isAnima
  );
  const localRefinerIsAnima = $derived(
    generation.isNovelAi ? generation.novelaiSettings.local_architecture === "anima" : generation.isAnima
  );

  const effectiveMethod = $derived(generation.effectiveUpscaleMethod);
  const isNaiEnhance = $derived(effectiveMethod === NOVELAI_ENHANCE_UPSCALE_METHOD);

  // Keep Opus allowance populated so inline Enhance Anlas quotes do not jump.
  $effect(() => {
    if (
      generation.isNovelAi &&
      generation.upscaleEnabled &&
      isNaiEnhance &&
      novelai.apiKeyConfigured
    ) {
      void novelai.ensureSubscription();
    }
  });

  const enhance = $derived(generation.novelaiSettings.enhance);
  const enhanceBaseSize = $derived.by(() => {
    if (generation.mode === "outpainting") {
      const outW = generation.width + generation.outpaintLeft + generation.outpaintRight;
      const outH = generation.height + generation.outpaintTop + generation.outpaintBottom;
      return generation.novelaiSettings.outpaint_max_resolution
        ? maxNovelAiResolutionForAspect(outW, outH)
        : fitNovelAiInfillDimensions(outW, outH);
    }
    return {
      width: snapDimension(generation.width),
      height: snapDimension(generation.height),
    };
  });
  const enhanceScaleOpts = $derived(
    resolveEnhanceScaleOptions(enhanceBaseSize.width, enhanceBaseSize.height, enhance.scale),
  );
  const enhanceDenoise = $derived(resolveEnhanceDenoise(enhance));

  function enhanceCostFor(size: { width: number; height: number }, strength: number): number {
    if (!(size.width > 0 && size.height > 0)) return 0;
    const model = generation.novelAiModel;
    const refs = generation.novelaiSettings.director_references;
    // Queued Enhance always submits as img2img, never infill.
    const activeRefs = novelAiActiveDirectorReferenceCount(model, refs, false);
    const forcedHigh = novelAiEffortForcedByPreciseReference(model, refs, false);
    const mediumEffort = novelAiUsesMediumEffort(
      model,
      generation.novelaiSettings.effort,
      forcedHigh,
    );
    return estimateNovelAiCost({
      width: size.width,
      height: size.height,
      steps: mediumEffort ? NOVELAI_MEDIUM_EFFORT.steps : generation.steps,
      mediumEffort,
      nSamples: 1,
      strength,
      isOpus: novelai.isOpus,
      opusExhausted:
        naiV5Variant(generation.checkpoint) !== null && novelai.opusAllowanceEmpty,
      vibeEncodes: 0,
      preciseReferences: activeRefs,
    });
  }

  function enhanceSizeLabel(size: { width: number; height: number }): string {
    return locale.t("novelai.enhance.size", {
      width: String(size.width),
      height: String(size.height),
    });
  }

  function enhanceCostLabel(anlas: number): string {
    return anlas === 0
      ? locale.t("novelai.enhance.free")
      : locale.t("novelai.enhance.cost", { anlas: String(anlas) });
  }

  const oneXCost = $derived(enhanceCostFor(enhanceScaleOpts.oneXSize, enhanceDenoise.strength));
  const midCost = $derived(enhanceCostFor(enhanceScaleOpts.midSize, enhanceDenoise.strength));
  const maxCost = $derived(enhanceCostFor(enhanceScaleOpts.maxSize, enhanceDenoise.strength));
  const singleEnhanceCost = $derived(
    enhanceCostFor(enhanceScaleOpts.targetSize, enhanceDenoise.strength),
  );
  const totalEnhanceCost = $derived(singleEnhanceCost * Math.max(1, generation.batchSize));
  const activeRefSummary = $derived(
    describeActiveNovelAiDirectorReferences(
      generation.novelAiModel,
      generation.novelaiSettings.director_references,
      false,
      savedCharacters.characters,
    ),
  );
  const activeRefTargets = $derived(
    formatActivePreciseRefTargets(activeRefSummary.items, (baseType) =>
      locale.t(novelAiReferenceLabelKey(baseType)),
    ),
  );

  let magnitudeDraft = $state<string | null>(null);
  const magnitudeStep = $derived(Math.round(clampMagnitude(enhance.magnitude)));

  function setEnhanceScale(choice: EnhanceScaleChoice) {
    generation.updateNovelAiEnhance({ scale: choice });
  }

  function onMagnitudeSliderInput(e: Event) {
    magnitudeDraft = null;
    generation.updateNovelAiEnhance({
      magnitude: clampMagnitude(Number((e.currentTarget as HTMLInputElement).value)),
    });
  }

  function onMagnitudeBoxInput(e: Event) {
    const raw = (e.currentTarget as HTMLInputElement).value;
    magnitudeDraft = raw;
    if (raw.trim() === "") return;
    const value = Number(raw);
    if (Number.isFinite(value)) {
      generation.updateNovelAiEnhance({ magnitude: value });
    }
  }

  function onMagnitudeBoxBlur() {
    magnitudeDraft = null;
    generation.updateNovelAiEnhance({ magnitude: clampMagnitude(enhance.magnitude) });
  }

  function toggleEnhanceAdvanced() {
    if (!enhance.use_advanced) {
      const denoise = magnitudeToDenoise(enhance.magnitude);
      generation.updateNovelAiEnhance({
        use_advanced: true,
        strength: denoise.strength,
        noise: denoise.noise,
      });
      return;
    }
    generation.updateNovelAiEnhance({ use_advanced: false });
  }

  onMount(async () => {
    await ipcListen("download:progress", (event: any) => {
      const data = event.payload as {
        filename: string;
        downloaded: number;
        total: number;
        done: boolean;
      };
      if (data.done) {
        dlBytes = 0;
        dlTotal = 0;
      } else {
        dlBytes = data.downloaded;
        dlTotal = data.total;
      }
    });
  });

  // All options: installed models + recommended that aren't installed yet
  function getModelOptions() {
    const installed = models.upscaleModels;
    const options: { value: string; label: string; needsDownload: boolean }[] = [];

    // Add recommended models first
    for (const rec of recommendedModels) {
      const isInstalled = installed.includes(rec.filename);
      options.push({
        value: rec.filename,
        label: isInstalled ? rec.label : `⬇ ${rec.label}`,
        needsDownload: !isInstalled,
      });
    }

    // Add other installed models
    for (const m of installed) {
      if (!recommendedModels.some((r) => r.filename === m)) {
        options.push({ value: m, label: m, needsDownload: false });
      }
    }

    return options;
  }

  async function handleModelSelect(filename: string) {
    const rec = recommendedModels.find((r) => r.filename === filename);
    const isInstalled = models.upscaleModels.includes(filename);

    if (rec && !isInstalled) {
      downloading = filename;
      downloadError = null;
      try {
        await downloadModel(rec.url, "upscale_models", rec.filename);
        // Refresh models list so it shows as installed
        await models.refresh();
      } catch (e) {
        downloadError = `Download failed: ${e}`;
        generation.upscaleModel = null;
        return;
      } finally {
        downloading = null;
      }
    }

    generation.upscaleModel = filename;

    // Auto-update scale based on model name (e.g., "OmniSR_X4_DIV2K" → 4x)
    const detectedScale = extractScaleFromModel(filename);
    if (detectedScale !== null) {
      generation.upscaleScale = detectedScale;
      // Target-scale cap can never exceed what this model natively produces.
      if (generation.upscaleTargetScale > detectedScale) {
        generation.upscaleTargetScale = detectedScale;
      }
    }
  }
</script>

<div class="space-y-3">
  <!-- Enable toggle -->
  <div class="flex items-center justify-between">
    <label class="text-xs text-neutral-400">{locale.t('generation.upscale.title')}<InfoTip text={locale.t('generation.upscale.tip')} /></label>
    <button
      class="relative w-10 h-5 rounded-full transition-colors {generation.upscaleEnabled
        ? 'bg-indigo-600'
        : 'bg-neutral-700'}"
      onclick={() => {
        generation.upscaleEnabled = !generation.upscaleEnabled;
        generation.saveSettings();
      }}
      role="switch"
      aria-checked={generation.upscaleEnabled}
    >
      <span
        class="absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white transition-transform {generation.upscaleEnabled
          ? 'translate-x-5'
          : ''}"
      ></span>
    </button>
  </div>

  {#if generation.upscaleEnabled}
    <!-- Refine only (img2img): skip the base sampling pass, upscale the input image directly -->
    {#if generation.mode === "img2img" && !isNaiEnhance}
      <div class="flex items-center gap-2">
        <input
          type="checkbox"
          id="upscale-refine-only"
          bind:checked={generation.refineOnly}
          class="w-4 h-4 accent-indigo-500 rounded"
        />
        <label for="upscale-refine-only" class="text-xs text-neutral-400">
          {locale.t('generation.upscale.refine_only_label')}<InfoTip text={locale.t('generation.upscale.refine_only_tip')} />
        </label>
      </div>
    {/if}

    <!-- Method -->
    <div>
      <label class="block text-xs text-neutral-400 mb-1">
        {locale.t('generation.upscale.method')}<InfoTip
          text={isNaiEnhance
            ? locale.t('generation.upscale.novelai_enhance_note')
            : effectiveMethod === "seedvr2"
              ? locale.t('generation.upscale.seedvr2_note')
              : effectiveMethod === "kandinsky_sr"
                ? locale.t('generation.upscale.kandinsky_sr_note')
                : locale.t('generation.upscale.method_tip')}
        />
      </label>
      <select
        value={effectiveMethod}
        onchange={(e) => {
          generation.upscaleMethod = (e.currentTarget as HTMLSelectElement).value as
            | "algorithmic"
            | "model"
            | "seedvr2"
            | "kandinsky_sr"
            | "novelai_enhance";
          generation.saveSettings();
        }}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
      >
        {#if generation.isNovelAi}
          <option value="novelai_enhance">{locale.t('generation.upscale.method_novelai_enhance_option')}</option>
        {/if}
        <option value="model">{locale.t('generation.upscale.method_model_option')}</option>
        <option value="algorithmic">{locale.t('generation.upscale.method_algorithmic_option')}</option>
        <option value="seedvr2">{locale.t('generation.upscale.method_seedvr2_option')}</option>
        <option value="kandinsky_sr">{locale.t('generation.upscale.method_kandinsky_sr_option')}</option>
      </select>
    </div>

    {#if isNaiEnhance}
      <div class="space-y-3">
        <div>
          <span class="block text-xs text-neutral-400 mb-1.5">
            {locale.t("novelai.enhance.upscale_amount")}
          </span>
          <div class="flex flex-wrap gap-1.5">
            <button
              type="button"
              class="min-w-0 flex-1 rounded-lg border px-2.5 py-1.5 text-left text-xs transition-colors {enhanceScaleOpts.effectiveChoice ===
              '1x'
                ? 'border-indigo-500/60 bg-neutral-800/80 text-neutral-100'
                : 'border-neutral-700 bg-neutral-950 text-neutral-300 hover:bg-neutral-800'}"
              onclick={() => setEnhanceScale("1x")}
            >
              <span class="block font-medium">{locale.t("novelai.enhance.scale_1x")}</span>
              <span class="mt-0.5 block text-[11px] tabular-nums text-neutral-500">
                {enhanceSizeLabel(enhanceScaleOpts.oneXSize)}
              </span>
              <span class="mt-0.5 block text-[11px] tabular-nums text-neutral-400">
                {enhanceCostLabel(oneXCost)}
              </span>
            </button>
            {#if enhanceScaleOpts.midScaleAvailable}
              <button
                type="button"
                class="min-w-0 flex-1 rounded-lg border px-2.5 py-1.5 text-left text-xs transition-colors {enhanceScaleOpts.effectiveChoice ===
                '1.5x'
                  ? 'border-indigo-500/60 bg-neutral-800/80 text-neutral-100'
                  : 'border-neutral-700 bg-neutral-950 text-neutral-300 hover:bg-neutral-800'}"
                onclick={() => setEnhanceScale("1.5x")}
              >
                <span class="block font-medium">{locale.t("novelai.enhance.scale_1_5x")}</span>
                <span class="mt-0.5 block text-[11px] tabular-nums text-neutral-500">
                  {enhanceSizeLabel(enhanceScaleOpts.midSize)}
                </span>
                <span class="mt-0.5 block text-[11px] tabular-nums text-neutral-400">
                  {enhanceCostLabel(midCost)}
                </span>
              </button>
            {/if}
            {#if enhanceScaleOpts.maxScaleAvailable}
              <button
                type="button"
                class="min-w-0 flex-1 rounded-lg border px-2.5 py-1.5 text-left text-xs transition-colors {enhanceScaleOpts.effectiveChoice ===
                'max'
                  ? 'border-indigo-500/60 bg-neutral-800/80 text-neutral-100'
                  : 'border-neutral-700 bg-neutral-950 text-neutral-300 hover:bg-neutral-800'}"
                onclick={() => setEnhanceScale("max")}
              >
                <span class="block font-medium">{locale.t("novelai.enhance.scale_max")}</span>
                <span class="mt-0.5 block text-[11px] tabular-nums text-neutral-500">
                  {enhanceSizeLabel(enhanceScaleOpts.maxSize)}
                </span>
                <span class="mt-0.5 block text-[11px] tabular-nums text-neutral-400">
                  {enhanceCostLabel(maxCost)}
                </span>
              </button>
            {/if}
          </div>
        </div>

        {#if !enhance.use_advanced}
          <div use:scrollCapture>
            <div class="flex items-center justify-between text-xs text-neutral-400 mb-1">
              <span>
                {locale.t("novelai.enhance.magnitude")}<InfoTip text={locale.t("novelai.enhance.magnitude_hint")} />
              </span>
              <input
                type="number"
                min={MAGNITUDE_MIN}
                max={MAGNITUDE_MAX}
                step="0.01"
                aria-label={locale.t("novelai.enhance.magnitude")}
                value={magnitudeDraft ?? String(enhance.magnitude)}
                oninput={onMagnitudeBoxInput}
                onblur={onMagnitudeBoxBlur}
                class="w-16 rounded-md border border-neutral-700 bg-neutral-950 px-2 py-0.5 text-right text-xs tabular-nums text-neutral-100 focus:border-indigo-500 focus:outline-none"
              />
            </div>
            <input
              type="range"
              min={MAGNITUDE_MIN}
              max={MAGNITUDE_MAX}
              step="1"
              aria-label={locale.t("novelai.enhance.magnitude")}
              value={magnitudeStep}
              oninput={onMagnitudeSliderInput}
              class="w-full accent-indigo-500"
            />
          </div>
        {:else}
          <div class="space-y-3">
            <div use:scrollCapture>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                <span>
                  {locale.t("novelai.enhance.strength")}<InfoTip text={locale.t("novelai.enhance.strength_hint")} />
                </span>
                <EditableValue
                  value={enhance.strength}
                  min={ENHANCE_STRENGTH_MIN}
                  max={ENHANCE_STRENGTH_MAX}
                  step={0.01}
                  decimals={2}
                  onchange={(v) => generation.updateNovelAiEnhance({ strength: clampEnhanceStrength(v) })}
                />
              </label>
              <input
                type="range"
                min={ENHANCE_STRENGTH_MIN}
                max={ENHANCE_STRENGTH_MAX}
                step="0.01"
                aria-label={locale.t("novelai.enhance.strength")}
                value={enhance.strength}
                oninput={(e) =>
                  generation.updateNovelAiEnhance({
                    strength: clampEnhanceStrength(Number(e.currentTarget.value)),
                  })}
                class="w-full accent-indigo-500"
              />
            </div>

            <div use:scrollCapture>
              <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
                <span>
                  {locale.t("novelai.enhance.noise")}<InfoTip text={locale.t("novelai.enhance.noise_hint")} />
                </span>
                <EditableValue
                  value={enhance.noise}
                  min={ENHANCE_NOISE_MIN}
                  max={ENHANCE_NOISE_MAX}
                  step={0.01}
                  decimals={2}
                  onchange={(v) => generation.updateNovelAiEnhance({ noise: clampEnhanceNoise(v) })}
                />
              </label>
              <input
                type="range"
                min={ENHANCE_NOISE_MIN}
                max={ENHANCE_NOISE_MAX}
                step="0.01"
                aria-label={locale.t("novelai.enhance.noise")}
                value={enhance.noise}
                oninput={(e) =>
                  generation.updateNovelAiEnhance({
                    noise: clampEnhanceNoise(Number(e.currentTarget.value)),
                  })}
                class="w-full accent-indigo-500"
              />
            </div>
          </div>
        {/if}

        <div class="flex items-center justify-between gap-2">
          <button
            type="button"
            class="text-xs font-medium text-indigo-400 hover:text-indigo-300"
            onclick={toggleEnhanceAdvanced}
          >
            {enhance.use_advanced
              ? locale.t("novelai.enhance.hide_advanced")
              : locale.t("novelai.enhance.show_advanced")}
          </button>
          <span class="text-xs tabular-nums text-neutral-400">
            {enhanceSizeLabel(enhanceScaleOpts.targetSize)}
            {#if generation.batchSize > 1}
              &times; {generation.batchSize}
            {/if}
            &middot; {enhanceCostLabel(totalEnhanceCost)}
          </span>
        </div>

        {#if activeRefSummary.count > 0}
          <p class="rounded-lg border border-amber-500/45 bg-amber-500/10 px-2.5 py-1.5 text-[11px] text-amber-200">
            {locale.t("generation.novelai.reference.image_enhance_active", {
              count: String(activeRefSummary.count),
              modes: activeRefTargets.detailed,
              anlas: String(activeRefSummary.anlas * Math.max(1, generation.batchSize)),
            })}
          </p>
        {/if}
      </div>
    {/if}

    {#if effectiveMethod === "algorithmic" || effectiveMethod === "seedvr2" || effectiveMethod === "kandinsky_sr"}
      <!-- Scale -->
      <div use:scrollCapture>
        <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>{locale.t('generation.upscale.scale')}<InfoTip text={locale.t('generation.upscale.scale_tip')} /></span>
          <EditableValue value={generation.upscaleScale} min={1} max={4} step={0.5} decimals={1} suffix="x" onchange={(v) => generation.upscaleScale = v} />
        </label>
        <input
          type="range"
          bind:value={generation.upscaleScale}
          min="1"
          max="4"
          step="0.5"
          class="w-full accent-indigo-500"
        />
      </div>
    {/if}

    <!-- SeedVR2: one-step restoration model, no tunables beyond scale -->
    {#if effectiveMethod === "seedvr2"}
      {#if !seedvr2Installed}
        <button
          class="w-full rounded-lg bg-neutral-800 border border-neutral-700 px-3 py-2 text-xs text-neutral-100 hover:border-indigo-500 transition-colors disabled:opacity-50"
          disabled={downloading !== null}
          onclick={downloadSeedvr2}
        >
          {locale.t('generation.upscale.seedvr2_download')}
        </button>
      {/if}
    {:else if effectiveMethod === "kandinsky_sr"}
      {#if !kandinskySrInstalled}
        <button
          class="w-full rounded-lg bg-neutral-800 border border-neutral-700 px-3 py-2 text-xs text-neutral-100 hover:border-indigo-500 transition-colors disabled:opacity-50"
          disabled={downloading !== null}
          onclick={downloadKandinskySr}
        >
          {locale.t('generation.upscale.kandinsky_sr_download')}
        </button>
      {/if}

      <div use:scrollCapture>
        <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>{locale.t('generation.upscale.creativity')}<InfoTip text={locale.t('generation.upscale.creativity_tip')} /></span>
          <EditableValue value={generation.upscaleCreativity} min={0} max={8} step={0.25} decimals={2} onchange={(v) => generation.upscaleCreativity = v} />
        </label>
        <input
          type="range"
          bind:value={generation.upscaleCreativity}
          min="0"
          max="8"
          step="0.25"
          class="w-full accent-indigo-500"
        />
      </div>

      <div use:scrollCapture>
        <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>{locale.t('generation.upscale.tile_size')}<InfoTip text={locale.t('generation.upscale.tile_size_tip')} /></span>
          <EditableValue value={generation.upscaleTileSize} min={512} max={2048} step={64} suffix="px" onchange={(v) => generation.upscaleTileSize = v} />
        </label>
        <input
          type="range"
          bind:value={generation.upscaleTileSize}
          min="512"
          max="2048"
          step="64"
          class="w-full accent-indigo-500"
        />
      </div>
    {/if}

    {#if effectiveMethod === "seedvr2" || effectiveMethod === "kandinsky_sr"}
      {#if downloading}
        <div class="bg-neutral-800/80 rounded-lg px-3 py-2">
          <div class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span class="flex items-center gap-1.5 truncate mr-2">
              <Spinner size="h-3 w-3" />
              <span class="truncate">{locale.t('generation.upscale.downloading', { model: downloading || '' })}</span>
            </span>
            {#if dlTotal > 0}
              <span class="shrink-0 tabular-nums">{locale.formatBytes(dlBytes)} / {locale.formatBytes(dlTotal)} ({dlPercent}%)</span>
            {/if}
          </div>
          {#if dlTotal > 0}
            <div class="w-full bg-neutral-700 rounded-full h-1.5 overflow-hidden">
              <div
                class="bg-indigo-400 h-full rounded-full transition-[width] duration-300 ease-out"
                style="width: {dlPercent}%"
              ></div>
            </div>
          {/if}
        </div>
      {/if}
      {#if downloadError}
        <p class="text-xs text-red-400">{downloadError}</p>
      {/if}
    {/if}

    <!-- Upscale Model (only for model method) -->
    {#if effectiveMethod === "model"}
      <div>
        <label class="block text-xs text-neutral-400 mb-1">
          {locale.t('generation.upscale.model')}<InfoTip text={recommendedModels.find(r => r.filename === generation.upscaleModel)?.description || locale.t('generation.upscale.model_tip')} />
        </label>
        <select
          value={generation.upscaleModel ?? ""}
          onchange={(e) => handleModelSelect((e.target as HTMLSelectElement).value)}
          disabled={downloading !== null}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-50"
        >
          <option value="">{locale.t('generation.upscale.select_model')}</option>
          {#each getModelOptions() as opt}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
        {#if downloading}
          <div class="mt-2 bg-neutral-800/80 rounded-lg px-3 py-2">
            <div class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
              <span class="truncate mr-2">{locale.t('generation.upscale.downloading', { model: downloading || '' })}</span>
              {#if dlTotal > 0}
                <span class="shrink-0 tabular-nums">{locale.formatBytes(dlBytes)} / {locale.formatBytes(dlTotal)} ({dlPercent}%)</span>
              {/if}
            </div>
            {#if dlTotal > 0}
              <div class="w-full bg-neutral-700 rounded-full h-1.5 overflow-hidden">
                <div
                  class="bg-indigo-400 h-full rounded-full transition-[width] duration-300 ease-out"
                  style="width: {dlPercent}%"
                ></div>
              </div>
            {:else}
              <div class="w-full bg-neutral-700 rounded-full h-1.5 overflow-hidden">
                <div class="bg-indigo-400 h-full rounded-full w-1/3 animate-pulse"></div>
              </div>
            {/if}
          </div>
        {/if}
        {#if downloadError}
          <p class="text-xs text-red-400 mt-1">{downloadError}</p>
        {/if}
      </div>

      <!-- Target scale cap (optional): resize the model's output down toward a -->
      <!-- lower multiplier instead of always refining at the model's full native scale. -->
      <div class="flex items-center gap-2">
        <input
          type="checkbox"
          id="upscale-target-scale-enabled"
          bind:checked={generation.upscaleTargetScaleEnabled}
          class="w-4 h-4 accent-indigo-500 rounded"
        />
        <label for="upscale-target-scale-enabled" class="text-xs text-neutral-400">
          {locale.t('generation.upscale.target_scale_label')}<InfoTip text={locale.t('generation.upscale.target_scale_tip')} />
        </label>
      </div>
      {#if generation.upscaleTargetScaleEnabled}
        <div use:scrollCapture>
          <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
            <span>{locale.t('generation.upscale.target_scale')}<InfoTip text={locale.t('generation.upscale.target_scale_value_tip')} /></span>
            <EditableValue value={generation.upscaleTargetScale} min={1} max={modelNativeScale} step={0.5} decimals={1} suffix="x" onchange={(v) => generation.upscaleTargetScale = Math.min(v, modelNativeScale)} />
          </label>
          <input
            type="range"
            value={Math.min(generation.upscaleTargetScale, modelNativeScale)}
            oninput={(e) => generation.upscaleTargetScale = parseFloat((e.target as HTMLInputElement).value)}
            min="1"
            max={modelNativeScale}
            step="0.5"
            class="w-full accent-indigo-500"
          />
        </div>
      {/if}
    {/if}

    <!-- Refine-pass knobs don't apply to SeedVR2, Kandinsky ImageSR 2.0, or NovelAI Enhance. -->
    {#if effectiveMethod !== "seedvr2" && effectiveMethod !== "kandinsky_sr" && effectiveMethod !== NOVELAI_ENHANCE_UPSCALE_METHOD}
    <div class="grid grid-cols-2 gap-3">
      <!-- Denoise -->
      <div use:scrollCapture>
        <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>{locale.t('generation.upscale.denoise')}<InfoTip text={locale.t('generation.upscale.denoise_tip')} /></span>
          <EditableValue value={generation.upscaleDenoise} min={0} max={1} step={0.05} decimals={2} onchange={(v) => generation.upscaleDenoise = v} />
        </label>
        <input
          type="range"
          bind:value={generation.upscaleDenoise}
          min="0"
          max="1"
          step="0.05"
          class="w-full accent-indigo-500"
        />
      </div>

      <!-- Steps -->
      <div use:scrollCapture>
        <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>{locale.t('generation.upscale.steps')}<InfoTip text={locale.t('generation.upscale.steps_tip')} /></span>
          <EditableValue value={generation.upscaleSteps} min={1} max={50} step={1} onchange={(v) => generation.upscaleSteps = v} />
        </label>
        <input
          type="range"
          bind:value={generation.upscaleSteps}
          min="1"
          max="50"
          step="1"
          class="w-full accent-indigo-500"
        />
      </div>
    </div>

    {#if generation.isNovelAi && generation.upscaleDenoise > 0.2}
      <p class="text-[11px] text-amber-500/90">{locale.t('generation.upscale.denoise_novelai_warning')}</p>
    {/if}

    <!-- Tiling toggle -->
    {#if localRefinerForcedTiling && !generation.upscaleFastRefine}
      <div class="flex items-center gap-2">
        <input
          type="checkbox"
          checked={true}
          disabled
          class="w-4 h-4 accent-indigo-500 rounded opacity-50"
        />
        <label class="text-xs text-neutral-400">
          {locale.t('generation.upscale.tiling_forced_label')}<InfoTip text={locale.t('generation.upscale.tiling_forced_tip')} />
        </label>
      </div>
    {:else if !generation.upscaleFastRefine}
      <div class="flex items-center gap-2">
        <input
          type="checkbox"
          id="upscale-tiling"
          bind:checked={generation.upscaleTiling}
          class="w-4 h-4 accent-indigo-500 rounded"
        />
        <label for="upscale-tiling" class="text-xs text-neutral-400">
          {locale.t('generation.upscale.tiling_label')}<InfoTip text={locale.t('generation.upscale.tiling_tip')} />
        </label>
      </div>
    {/if}

    <!-- Fast refine (skip MultiDiffusion / tiled VAE) -->
    <div class="flex items-center gap-2">
      <input
        type="checkbox"
        id="upscale-fast-refine"
        bind:checked={generation.upscaleFastRefine}
        class="w-4 h-4 accent-indigo-500 rounded"
      />
      <label for="upscale-fast-refine" class="text-xs text-neutral-400">
        {locale.t('generation.upscale.fast_refine_label')}<InfoTip text={locale.t('generation.upscale.fast_refine_tip')} />
      </label>
    </div>
    {#if generation.upscaleFastRefine && localRefinerIsAnima}
      <p class="text-[11px] text-amber-500/90">{locale.t('generation.upscale.fast_refine_anima_warning')}</p>
    {/if}

    <!-- Tile Size (shown when tiling enabled or forced for Anima) -->
    {#if (generation.upscaleTiling || localRefinerForcedTiling) && !generation.upscaleFastRefine}
    <div use:scrollCapture>
      <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
        <span>{locale.t('generation.upscale.tile_size')}<InfoTip text={locale.t('generation.upscale.tile_size_tip')} /></span>
        <EditableValue value={generation.upscaleTileSize} min={256} max={2048} step={64} suffix="px" onchange={(v) => generation.upscaleTileSize = v} />
      </label>
      <input
        type="range"
        bind:value={generation.upscaleTileSize}
        min="256"
        max="2048"
        step="64"
        class="w-full accent-indigo-500"
      />
    </div>
    {/if}

    <!-- Soft Guidance toggle -->
    <div class="flex items-center gap-2">
      <input
        type="checkbox"
        id="upscale-soft-guidance"
        bind:checked={generation.upscaleSoftGuidance}
        class="w-4 h-4 accent-indigo-500 rounded"
      />
      <label for="upscale-soft-guidance" class="text-xs text-neutral-400">
        {locale.t('generation.upscale.soft_guidance_label')}<InfoTip text={locale.t('generation.upscale.soft_guidance_tip')} />
      </label>
    </div>

    <!-- Soft Guidance Multiplier (shown when soft guidance enabled) -->
    {#if generation.upscaleSoftGuidance}
    <div use:scrollCapture>
      <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
        <span>{locale.t('generation.upscale.soft_guidance_multiplier')}<InfoTip text={locale.t('generation.upscale.soft_guidance_multiplier_tip')} /></span>
        <EditableValue value={generation.upscaleSoftGuidanceMultiplier} min={0} max={1} step={0.05} decimals={2} onchange={(v) => generation.upscaleSoftGuidanceMultiplier = v} />
      </label>
      <input
        type="range"
        bind:value={generation.upscaleSoftGuidanceMultiplier}
        min="0"
        max="1"
        step="0.05"
        class="w-full accent-indigo-500"
      />
    </div>
    {/if}
    {/if}

  {/if}
</div>
