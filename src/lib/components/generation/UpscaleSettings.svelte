<script lang="ts">
  import { generation } from "../../stores/generation.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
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
      onclick={() => (generation.upscaleEnabled = !generation.upscaleEnabled)}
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
    {#if generation.mode === "img2img"}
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
      <label class="block text-xs text-neutral-400 mb-1">{locale.t('generation.upscale.method')}<InfoTip text={generation.upscaleMethod === "seedvr2" ? locale.t('generation.upscale.seedvr2_note') : generation.upscaleMethod === "kandinsky_sr" ? locale.t('generation.upscale.kandinsky_sr_note') : locale.t('generation.upscale.method_tip')} /></label>
      <select
        bind:value={generation.upscaleMethod}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
      >
        <option value="model">{locale.t('generation.upscale.method_model_option')}</option>
        <option value="algorithmic">{locale.t('generation.upscale.method_algorithmic_option')}</option>
        <option value="seedvr2">{locale.t('generation.upscale.method_seedvr2_option')}</option>
        <option value="kandinsky_sr">{locale.t('generation.upscale.method_kandinsky_sr_option')}</option>
      </select>
    </div>

    {#if generation.upscaleMethod === "algorithmic" || generation.upscaleMethod === "seedvr2" || generation.upscaleMethod === "kandinsky_sr"}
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
    {#if generation.upscaleMethod === "seedvr2"}
      {#if !seedvr2Installed}
        <button
          class="w-full rounded-lg bg-neutral-800 border border-neutral-700 px-3 py-2 text-xs text-neutral-100 hover:border-indigo-500 transition-colors disabled:opacity-50"
          disabled={downloading !== null}
          onclick={downloadSeedvr2}
        >
          {locale.t('generation.upscale.seedvr2_download')}
        </button>
      {/if}
    {:else if generation.upscaleMethod === "kandinsky_sr"}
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

    {#if generation.upscaleMethod === "seedvr2" || generation.upscaleMethod === "kandinsky_sr"}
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
    {#if generation.upscaleMethod === "model"}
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

    <!-- Refine-pass knobs don't apply to SeedVR2 or Kandinsky ImageSR 2.0. -->
    {#if generation.upscaleMethod !== "seedvr2" && generation.upscaleMethod !== "kandinsky_sr"}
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
