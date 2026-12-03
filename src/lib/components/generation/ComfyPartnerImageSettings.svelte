<script lang="ts">
  import { generation } from "../../stores/generation.svelte.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { progress } from "../../stores/progress.svelte.js";
  import { estimateComfyImageUsd } from "../../utils/comfyImageModels.js";
  import { COMFY_CREDITS_URL, formatUsd } from "../../utils/openrouterUi.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import EditableValue from "../ui/EditableValue.svelte";
  import { scrollCapture } from "../../utils/scrollCapture.js";

  const spec = $derived(generation.comfyPartnerModel);
  const randomSeed = $derived(generation.seed === "-1");
  const estimatedUsd = $derived(
    spec
      ? estimateComfyImageUsd(
          spec.id,
          generation.comfyPartnerResolution,
          generation.comfyPartnerQuality,
          generation.batchSize,
        )
      : null,
  );
</script>

{#if spec}
  <div class="rounded-lg border border-indigo-500/30 bg-indigo-500/5 p-3 space-y-2.5">
    <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
      <span class="font-medium text-indigo-200">{spec.label}</span>
      <div class="flex items-center gap-2 text-[11px]">
        <span class="text-neutral-300">
          {locale.t("generation.video.comfy_balance", {
            amount: formatUsd(comfyCredits.status?.effective_balance_usd ?? 0),
          })}
        </span>
        <a
          href={COMFY_CREDITS_URL}
          target="_blank"
          rel="noopener noreferrer"
          class="text-indigo-300 underline hover:text-indigo-200"
        >
          {locale.t("prompt_assistant.comfy_buy_credits")}
        </a>
      </div>
    </div>

    <div class="grid grid-cols-2 gap-2">
      {#if spec.resolutions.length > 0}
        <div>
          <label class="block text-[11px] text-neutral-400 mb-1" for="comfy-img-resolution">
            {locale.t("generation.video.comfy_resolution")}
          </label>
          <select
            id="comfy-img-resolution"
            value={generation.comfyPartnerResolution}
            onchange={(e) => {
              generation.comfyPartnerResolution = (e.currentTarget as HTMLSelectElement).value;
              generation.coerceComfyPartnerSettings();
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each spec.resolutions as res (res)}
              <option value={res}>{res}</option>
            {/each}
          </select>
        </div>
      {/if}

      <div>
        <label class="block text-[11px] text-neutral-400 mb-1" for="comfy-img-aspect">
          {locale.t("generation.video.aspect_ratio")}
        </label>
        <select
          id="comfy-img-aspect"
          value={generation.comfyPartnerAspectRatio}
          onchange={(e) => {
            generation.comfyPartnerAspectRatio = (e.currentTarget as HTMLSelectElement).value;
            generation.coerceComfyPartnerSettings();
            generation.saveSettings();
          }}
          class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
        >
          {#each spec.aspectRatios as ratio (ratio)}
            <option value={ratio}>
              {ratio === "auto" ? locale.t("generation.video.aspect_ratio_auto") : ratio}
            </option>
          {/each}
        </select>
      </div>

      {#if spec.qualities.length > 0}
        <div class="col-span-2">
          <label class="block text-[11px] text-neutral-400 mb-1" for="comfy-img-quality">
            {locale.t("generation.comfy_partner.quality")}
          </label>
          <select
            id="comfy-img-quality"
            value={generation.comfyPartnerQuality}
            onchange={(e) => {
              generation.comfyPartnerQuality = (e.currentTarget as HTMLSelectElement).value;
              generation.coerceComfyPartnerSettings();
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors capitalize"
          >
            {#each spec.qualities as q (q)}
              <option value={q}>{q}</option>
            {/each}
          </select>
        </div>
      {/if}
    </div>

    <div class="grid grid-cols-2 gap-2">
      {#if spec.supportsSeed}
        <div>
          <label class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span>
              {locale.t("generation.sampler.seed")}
              <InfoTip text={locale.t("generation.sampler.seed_tip")} />
            </span>
            <button
              type="button"
              class="text-[10px] px-1.5 py-0.5 rounded {randomSeed
                ? 'bg-indigo-600 text-white'
                : 'bg-neutral-700 text-neutral-300'} transition-colors"
              onclick={() => {
                generation.seed = randomSeed ? (progress.lastCompletedSeed ?? "0") : "-1";
                generation.saveSettings();
              }}
            >
              {locale.t("generation.sampler.seed_random")}
            </button>
          </label>
          <input
            type="text"
            inputmode="numeric"
            value={randomSeed ? "" : generation.seed}
            placeholder={locale.t("generation.sampler.random_display")}
            oninput={(e) => {
              const digits = e.currentTarget.value.replace(/\D/g, "");
              if (e.currentTarget.value !== digits) e.currentTarget.value = digits;
              generation.seed = digits === "" ? "-1" : digits;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          />
        </div>
      {/if}

      {#if spec.supportsBatch}
        <div use:scrollCapture>
          <label class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span>
              {locale.t("generation.sampler.batch_size")}
              <InfoTip text={locale.t("generation.sampler.batch_size_tip")} />
            </span>
            <EditableValue
              value={generation.batchSize}
              min={1}
              max={4}
              step={1}
              decimals={0}
              onchange={(v) => {
                generation.batchSize = Math.max(1, Math.min(4, Math.round(v)));
                generation.saveSettings();
              }}
            />
          </label>
          <input
            type="range"
            min="1"
            max="4"
            step="1"
            value={Math.min(4, Math.max(1, generation.batchSize))}
            oninput={(e) => {
              generation.batchSize = Number((e.currentTarget as HTMLInputElement).value);
              generation.saveSettings();
            }}
            class="w-full accent-indigo-500 mt-2"
          />
        </div>
      {/if}
    </div>

    <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-neutral-400">
      <span>
        {estimatedUsd !== null
          ? locale.t("generation.video.comfy_cost_estimate", { amount: formatUsd(estimatedUsd) })
          : locale.t("generation.video.comfy_cost_gpu_sec")}
      </span>
      {#if spec.supportsRefTags}
        <span class="text-neutral-500" title={locale.t("generation.video.comfy_ref_hint")}>
          @Image1
        </span>
      {/if}
    </div>
  </div>
{/if}
