<script lang="ts">
  /**
   * The NovelAI panel: everything NovelAI owns that ComfyUI has no equivalent
   * for, plus the characters and reference sub-panels.
   *
   * Sampler, steps and guidance are deliberately absent: those are top-level
   * generation params shared with ComfyUI, and they stay in the sampler panel
   * so switching backends does not move them.
   */
  import { generation } from "../../stores/generation.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import NovelAiReferences from "./NovelAiReferences.svelte";
  import InfoTip from "../ui/InfoTip.svelte";
  import EditableValue from "../ui/EditableValue.svelte";
  import {
    NAI_EFFORT_HIGH,
    NAI_EFFORT_MEDIUM,
    NAI_QUALITY_LIGHT,
    NAI_QUALITY_STANDARD,
    NOVELAI_MEDIUM_EFFORT,
    effectiveNovelAiQualityPreset,
    effectiveNovelAiUcPreset,
  } from "../../utils/novelaiModels.js";

  type QualityChoice = "standard" | "light" | "none";

  // The quality label carries an InfoTip button, and a <label> names its first
  // labelable descendant, so the select is tied to it by id instead.
  const uid = $props.id();
  const qualitySelectId = `${uid}-quality`;
  const cfgRescaleId = `${uid}-cfg-rescale`;
  const uncondScaleId = `${uid}-uncond-scale`;

  const nai = $derived(generation.novelaiSettings);
  const novelAiModel = $derived(generation.novelAiModel);
  const effectiveModel = $derived(generation.effectiveNovelAiModel);

  /**
   * Only the presets this model has are listed, and each dropdown shows the one
   * that will actually be sent. The stored pick is left alone, so Light or Furry
   * Focus come back when the user returns to a model that offers them.
   */
  const qualityChoices = $derived<QualityChoice[]>(
    effectiveModel?.lightQuality ? ["standard", "light", "none"] : ["standard", "none"],
  );
  const qualityChoice = $derived<QualityChoice>(
    !nai.quality_toggle
      ? "none"
      : effectiveNovelAiQualityPreset(effectiveModel, nai.quality_preset) === NAI_QUALITY_LIGHT
        ? "light"
        : "standard",
  );
  const ucPresets = $derived(effectiveModel?.ucPresets ?? []);
  const mediumEffort = $derived(generation.novelAiMediumEffort);
  const effortForcedHigh = $derived(generation.novelAiEffortForcedByPreciseReference);
  // Medium sends Heavy whatever is stored, so the dropdown shows Heavy and the
  // stored pick waits for High.
  const ucPreset = $derived(
    mediumEffort
      ? NOVELAI_MEDIUM_EFFORT.ucPreset
      : effectiveNovelAiUcPreset(effectiveModel, nai.uc_preset),
  );
  const efforts = [NAI_EFFORT_MEDIUM, NAI_EFFORT_HIGH] as const;
  // Anything but "medium" (or forced High by Precise Reference) is High, as on the backend.
  const effortChoice = $derived(
    !effortForcedHigh && nai.effort === NAI_EFFORT_MEDIUM ? NAI_EFFORT_MEDIUM : NAI_EFFORT_HIGH,
  );

  /** One dropdown over two stored fields: the on/off toggle and the stack. */
  function pickQuality(choice: QualityChoice) {
    if (choice === "none") {
      generation.updateNovelAiSettings({ quality_toggle: false });
      return;
    }
    generation.updateNovelAiSettings({
      quality_toggle: true,
      quality_preset: choice === "light" ? NAI_QUALITY_LIGHT : NAI_QUALITY_STANDARD,
    });
  }
  const localFacesArmed = $derived(
    nai.face_detail.enabled && nai.face_detail.detailer_engine === "local",
  );
  const naiFacesArmed = $derived(
    nai.face_detail.enabled && nai.face_detail.detailer_engine !== "local",
  );
  const localUpscaleArmed = $derived(
    generation.upscaleEnabled && generation.upscaleMethod !== "novelai_enhance",
  );
  const postProcessArmed = $derived(localUpscaleArmed || localFacesArmed);
  const localRefineNeedsCheckpoint = $derived(
    !(
      localUpscaleArmed &&
      !localFacesArmed &&
      (generation.upscaleMethod === "seedvr2" ||
        generation.upscaleMethod === "kandinsky_sr" ||
        generation.upscaleDenoise <= 0.001)
    ),
  );
  const bothPassesArmed = $derived(localUpscaleArmed && naiFacesArmed);

  function addLocalLora(name: string) {
    if (!name) return;
    if (nai.local_loras.some((l) => l.name === name)) return;
    generation.updateNovelAiSettings({
      local_loras: [
        ...nai.local_loras,
        { name, strength_model: 0.7, strength_clip: 0.7 },
      ],
    });
  }

  function updateLocalLoraStrength(index: number, strength: number) {
    generation.updateNovelAiSettings({
      local_loras: nai.local_loras.map((l, i) =>
        i === index ? { ...l, strength_model: strength, strength_clip: strength } : l,
      ),
    });
  }

  function removeLocalLora(index: number) {
    generation.updateNovelAiSettings({
      local_loras: nai.local_loras.filter((_, i) => i !== index),
    });
  }

  /**
   * The local model picker spans two folders, so the option value carries the
   * folder with it. A colon is safe as the separator: no filesystem this runs
   * on allows one in a file name, and only the first is split on so a
   * subfolder path survives intact.
   */
  const localModelValue = $derived(
    nai.local_checkpoint
      ? `${nai.local_model_category ?? "checkpoints"}:${nai.local_checkpoint}`
      : "",
  );

  /**
   * A split-file model is only loadable once its text encoder and VAE have both
   * been resolved. Selection fills them from the ModelSpec recommendation, and
   * that recommendation is deliberately omitted rather than substituted when
   * nothing installed is compatible, so an empty slot here means the companion
   * file is missing from disk.
   */
  const splitCompanionsMissing = $derived(
    !!nai.local_checkpoint &&
      nai.local_use_split_model &&
      (!nai.local_clip_model?.trim() || !nai.local_vae?.trim()),
  );

  function pickLocalModel(value: string) {
    if (!value) {
      generation.setNovelAiLocalCheckpoint(null);
      return;
    }
    const split = value.indexOf(":");
    generation.setNovelAiLocalCheckpoint(
      value.slice(split + 1),
      value.slice(0, split),
      models.textEncoders,
      models.vaes,
    );
  }
</script>

<div class="space-y-4">
  <NovelAiReferences />

  <div class="border-t border-neutral-800 pt-3 space-y-2">
    <span class="text-xs text-neutral-400">
      {locale.t("generation.novelai.advanced.title")}
    </span>

    {#if novelAiModel?.mediumEffort}
      <div class="text-[11px] text-neutral-500">
        <span class="flex items-center gap-2">
          {locale.t("generation.novelai.advanced.effort")}
          <InfoTip
            text={effortForcedHigh
              ? `${locale.t("generation.novelai.advanced.effort_desc")}\n\n${locale.t("generation.novelai.advanced.effort_forced_high")}`
              : mediumEffort
                ? `${locale.t("generation.novelai.advanced.effort_desc")}\n\n${locale.t("generation.novelai.advanced.effort_medium_note")}`
                : locale.t("generation.novelai.advanced.effort_desc")}
          />
        </span>
        <div
          class="mt-1 grid grid-cols-2 gap-1 rounded-md bg-neutral-950 border border-neutral-800 p-0.5"
          role="radiogroup"
          aria-label={locale.t("generation.novelai.advanced.effort")}
        >
          {#each efforts as effort (effort)}
            {@const active = effortChoice === effort}
            {@const disabled = effort === NAI_EFFORT_MEDIUM && effortForcedHigh}
            <button
              type="button"
              role="radio"
              aria-checked={active}
              {disabled}
              title={disabled ? locale.t("generation.novelai.advanced.effort_forced_high") : undefined}
              class="px-2 py-1 text-xs rounded transition-colors {active
                ? 'bg-neutral-700 text-neutral-50'
                : 'text-neutral-300 hover:bg-neutral-800'} disabled:opacity-50 disabled:cursor-not-allowed"
              onclick={() => generation.updateNovelAiSettings({ effort })}
            >
              {locale.t(`generation.novelai.advanced.effort_${effort}`)}
            </button>
          {/each}
        </div>
      </div>
    {/if}

    <div class="text-[11px] text-neutral-500">
      <span class="flex items-center gap-2">
        <label for={qualitySelectId}>{locale.t("generation.novelai.advanced.quality_toggle")}</label>
        <InfoTip text={locale.t("generation.novelai.advanced.quality_toggle_desc")} />
      </span>
      <select
        id={qualitySelectId}
        class="mt-1 w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-200 focus:outline-none focus:border-indigo-600"
        value={qualityChoice}
        onchange={(e) => pickQuality(e.currentTarget.value as QualityChoice)}
      >
        {#each qualityChoices as choice (choice)}
          <option value={choice}>
            {locale.t(`generation.novelai.advanced.quality_preset_${choice}`)}
          </option>
        {/each}
      </select>
    </div>

    <label class="block text-[11px] text-neutral-500">
      {locale.t("generation.novelai.advanced.uc_preset")}
      <select
        class="mt-1 w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-200 focus:outline-none focus:border-indigo-600 disabled:opacity-50 disabled:cursor-not-allowed"
        disabled={mediumEffort}
        value={String(ucPreset)}
        onchange={(e) => generation.updateNovelAiSettings({ uc_preset: Number(e.currentTarget.value) })}
      >
        {#each ucPresets as preset (preset)}
          <option value={String(preset)}>
            {locale.t(`generation.novelai.advanced.uc_preset_${preset}`)}
          </option>
        {/each}
      </select>
    </label>

    <label class="flex items-center gap-2 text-xs text-neutral-300">
      <input
        type="checkbox"
        class="accent-indigo-500"
        checked={nai.legacy_uc}
        onchange={(e) => generation.updateNovelAiSettings({ legacy_uc: e.currentTarget.checked })}
      />
      {locale.t("generation.novelai.advanced.legacy_uc")}
      <InfoTip text={locale.t("generation.novelai.advanced.legacy_uc_desc")} />
    </label>

    {#if effectiveModel?.varietyPlus}
      <label class="flex items-center gap-2 text-xs text-neutral-300">
        <input
          type="checkbox"
          class="accent-indigo-500"
          checked={nai.variety_plus}
          onchange={(e) => generation.updateNovelAiSettings({ variety_plus: e.currentTarget.checked })}
        />
        {locale.t("generation.novelai.advanced.variety_plus")}
        <InfoTip text={locale.t("generation.novelai.advanced.variety_plus_desc")} />
      </label>
    {/if}

    <label class="flex items-center gap-2 text-xs text-neutral-300">
      <input
        type="checkbox"
        class="accent-indigo-500"
        checked={nai.dynamic_thresholding}
        onchange={(e) =>
          generation.updateNovelAiSettings({ dynamic_thresholding: e.currentTarget.checked })}
      />
      {locale.t("generation.novelai.advanced.dynamic_thresholding")}
      <InfoTip text={locale.t("generation.novelai.advanced.dynamic_thresholding_desc")} />
    </label>

    <!-- The medium checkpoint has no CFG rescale; NovelAI's client hides it. -->
    {#if !mediumEffort}
      <div class="text-[11px] text-neutral-500">
        <span class="flex items-center justify-between">
          <span class="flex items-center gap-1.5">
            <label for={cfgRescaleId}>{locale.t("generation.novelai.advanced.cfg_rescale")}</label>
            <InfoTip text={locale.t("generation.novelai.advanced.cfg_rescale_desc")} />
          </span>
          <span class="tabular-nums">{nai.cfg_rescale.toFixed(2)}</span>
        </span>
        <input
          id={cfgRescaleId}
          type="range"
          min="0"
          max="1"
          step="0.02"
          class="w-full accent-indigo-500"
          value={nai.cfg_rescale}
          oninput={(e) =>
            generation.updateNovelAiSettings({ cfg_rescale: Number(e.currentTarget.value) })}
        />
      </div>
    {/if}

    <div class="text-[11px] text-neutral-500">
      <span class="flex items-center justify-between">
        <span class="flex items-center gap-1.5">
          <label for={uncondScaleId}>{locale.t("generation.novelai.advanced.uncond_scale")}</label>
          <InfoTip text={locale.t("generation.novelai.advanced.uncond_scale_desc")} />
        </span>
        <span class="tabular-nums">{nai.uncond_scale.toFixed(2)}</span>
      </span>
      <input
        id={uncondScaleId}
        type="range"
        min="0"
        max="1.5"
        step="0.05"
        class="w-full accent-indigo-500"
        value={nai.uncond_scale}
        oninput={(e) =>
          generation.updateNovelAiSettings({ uncond_scale: Number(e.currentTarget.value) })}
      />
    </div>
  </div>

  <div class="border-t border-neutral-800 pt-3 space-y-2">
    <label class="flex items-center gap-2 text-xs text-neutral-300">
      <input
        type="checkbox"
        class="accent-indigo-500"
        checked={nai.local_post_process}
        onchange={(e) =>
          generation.updateNovelAiSettings({ local_post_process: e.currentTarget.checked })}
      />
      {locale.t("generation.novelai.local.title")}
      <InfoTip text={locale.t("generation.novelai.local.desc")} />
    </label>

    {#if nai.local_post_process}
      {#if !localRefineNeedsCheckpoint}
        <p class="text-[11px] text-emerald-400/90">
          {locale.t("generation.novelai.local.checkpoint_free_active")}
        </p>
      {/if}

      {#if localRefineNeedsCheckpoint}
        <label class="block text-[11px] text-neutral-500">
          {locale.t("generation.novelai.local.checkpoint")}
          <select
            class="mt-1 w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-200 focus:outline-none focus:border-indigo-600"
            value={localModelValue}
            onchange={(e) => pickLocalModel(e.currentTarget.value)}
          >
            <option value="">{locale.t("generation.novelai.local.checkpoint_none")}</option>
            {#if models.checkpoints.length > 0}
              <optgroup label={locale.t("generation.novelai.local.group_checkpoints")}>
                {#each models.checkpoints as name (name)}
                  <option value={`checkpoints:${name}`}>{name}</option>
                {/each}
              </optgroup>
            {/if}
            {#if models.diffusionModels.length > 0}
              <optgroup label={locale.t("generation.novelai.local.group_diffusion")}>
                {#each models.diffusionModels as name (name)}
                  <option value={`diffusion_models:${name}`}>{name}</option>
                {/each}
              </optgroup>
            {/if}
          </select>
        </label>

        {#if nai.local_checkpoint && nai.local_use_split_model}
          {#if splitCompanionsMissing}
            <p class="text-[11px] text-amber-400/90">
              {locale.t("generation.novelai.local.split_missing")}
            </p>
          {:else}
            <p class="text-[11px] text-neutral-500">
              {locale.t("generation.novelai.local.auto_split", {
                clip: nai.local_clip_model ?? "",
                vae: nai.local_vae ?? "",
              })}
            </p>
          {/if}
        {/if}

        {#if nai.local_checkpoint}
          <label class="flex items-center gap-2 text-xs text-neutral-300">
            <input
              type="checkbox"
              class="accent-indigo-500"
              checked={nai.local_sampling_override}
              onchange={(e) => {
                const checked = e.currentTarget.checked;
                generation.updateNovelAiSettings({ local_sampling_override: checked });
                if (!checked) void generation.refreshNovelAiLocalSampling();
              }}
            />
            {locale.t("generation.novelai.local.sampling_override")}
            <InfoTip text={locale.t("generation.novelai.local.sampling_override_tip")} />
          </label>

          {#if nai.local_sampling_override}
            <div class="grid grid-cols-3 gap-1.5 pl-2 border-l border-neutral-800">
              <label class="block text-[10px] text-neutral-500">
                {locale.t("generation.novelai.local.sampler_label")}
                <select
                  class="mt-0.5 w-full px-1.5 py-1 text-[11px] rounded bg-neutral-950 border border-neutral-800 text-neutral-200 focus:outline-none focus:border-indigo-600"
                  value={nai.local_sampler ?? ""}
                  onchange={(e) =>
                    generation.updateNovelAiSettings({ local_sampler: e.currentTarget.value || null })}
                >
                  {#each models.samplers as s (s)}
                    <option value={s}>{s}</option>
                  {/each}
                  {#if nai.local_sampler && !models.samplers.includes(nai.local_sampler)}
                    <option value={nai.local_sampler}>{nai.local_sampler}</option>
                  {/if}
                </select>
              </label>
              <label class="block text-[10px] text-neutral-500">
                {locale.t("generation.novelai.local.scheduler_label")}
                <select
                  class="mt-0.5 w-full px-1.5 py-1 text-[11px] rounded bg-neutral-950 border border-neutral-800 text-neutral-200 focus:outline-none focus:border-indigo-600"
                  value={nai.local_scheduler ?? ""}
                  onchange={(e) =>
                    generation.updateNovelAiSettings({ local_scheduler: e.currentTarget.value || null })}
                >
                  {#each models.schedulers as sc (sc)}
                    <option value={sc}>{sc}</option>
                  {/each}
                  {#if nai.local_scheduler && !models.schedulers.includes(nai.local_scheduler)}
                    <option value={nai.local_scheduler}>{nai.local_scheduler}</option>
                  {/if}
                </select>
              </label>
              <div class="text-[10px] text-neutral-500 flex flex-col justify-between">
                <span>{locale.t("generation.novelai.local.cfg_label")}</span>
                <EditableValue
                  value={nai.local_cfg ?? 5.0}
                  min={0.5}
                  max={30}
                  step={0.5}
                  decimals={1}
                  onchange={(v) => generation.updateNovelAiSettings({ local_cfg: v })}
                />
              </div>
            </div>
          {:else if nai.local_sampler}
            <p class="text-[11px] text-neutral-500">
              {locale.t("generation.novelai.local.sampling", {
                sampler: nai.local_sampler,
                scheduler: nai.local_scheduler ?? "",
                cfg: (nai.local_cfg ?? 0).toFixed(1),
              })}
            </p>
          {/if}

          <div class="text-[11px] text-neutral-500">
            <span class="flex items-center gap-1.5">
              {locale.t("generation.novelai.local.prompt_mode")}
              <InfoTip text={locale.t("generation.novelai.local.prompt_mode_tip")} />
            </span>
            <select
              class="mt-1 w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-200 focus:outline-none focus:border-indigo-600"
              value={nai.local_prompt_mode}
              onchange={(e) =>
                generation.updateNovelAiSettings({
                  local_prompt_mode: e.currentTarget.value as "scene" | "quality_only" | "custom",
                })}
            >
              <option value="scene">{locale.t("generation.novelai.local.prompt_mode_scene")}</option>
              <option value="quality_only">{locale.t("generation.novelai.local.prompt_mode_quality_only")}</option>
              <option value="custom">{locale.t("generation.novelai.local.prompt_mode_custom")}</option>
            </select>
          </div>

          {#if nai.local_prompt_mode === "custom"}
            <div class="space-y-1.5 pl-2 border-l border-neutral-800">
              <textarea
                rows="2"
                class="w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-200 placeholder-neutral-600 focus:outline-none focus:border-indigo-600 resize-y"
                placeholder={locale.t("generation.novelai.local.custom_positive_placeholder")}
                value={nai.local_positive_prompt ?? ""}
                oninput={(e) =>
                  generation.updateNovelAiSettings({
                    local_positive_prompt: e.currentTarget.value,
                  })}
              ></textarea>
              <textarea
                rows="2"
                class="w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-200 placeholder-neutral-600 focus:outline-none focus:border-indigo-600 resize-y"
                placeholder={locale.t("generation.novelai.local.custom_negative_placeholder")}
                value={nai.local_negative_prompt ?? ""}
                oninput={(e) =>
                  generation.updateNovelAiSettings({
                    local_negative_prompt: e.currentTarget.value,
                  })}
              ></textarea>
            </div>
          {/if}

          {#if models.loras.length > 0 || nai.local_loras.length > 0}
            <div class="text-[11px] text-neutral-500 space-y-1">
              <span class="flex items-center gap-1.5">
                {locale.t("generation.novelai.local.loras")}
                <InfoTip text={locale.t("generation.novelai.local.loras_tip")} />
              </span>
              {#each nai.local_loras as lora, idx (lora.name)}
                <div class="flex items-center gap-1.5 bg-neutral-950 border border-neutral-800 rounded px-2 py-1">
                  <span class="min-w-0 flex-1 truncate text-[11px] text-neutral-200" title={lora.name}>
                    {lora.name}
                  </span>
                  <EditableValue
                    value={lora.strength_model}
                    min={-2}
                    max={5}
                    step={0.05}
                    decimals={2}
                    onchange={(v) => updateLocalLoraStrength(idx, v)}
                  />
                  <button
                    type="button"
                    class="text-neutral-500 hover:text-red-400 text-xs px-1"
                    aria-label={locale.t("common.remove")}
                    onclick={() => removeLocalLora(idx)}
                  >
                    &times;
                  </button>
                </div>
              {/each}
              {#if models.loras.length > 0}
                <select
                  class="w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-300 focus:outline-none focus:border-indigo-600"
                  value=""
                  onchange={(e) => {
                    const picked = e.currentTarget.value;
                    e.currentTarget.value = "";
                    addLocalLora(picked);
                  }}
                >
                  <option value="">{locale.t("generation.novelai.local.add_lora")}</option>
                  {#each models.loras as name (name)}
                    {#if !nai.local_loras.some((l) => l.name === name)}
                      <option value={name}>{name}</option>
                    {/if}
                  {/each}
                </select>
              {/if}
            </div>
          {/if}
        {/if}

        {#if !nai.local_checkpoint}
          <p class="text-[11px] text-amber-400/90">
            {locale.t("generation.novelai.local.checkpoint_required")}
          </p>
        {/if}
      {/if}

      {#if !postProcessArmed}
        <p class="text-[11px] text-amber-400/90">
          {locale.t("generation.novelai.local.nothing_to_do")}
        </p>
      {/if}

      {#if bothPassesArmed}
        <div class="text-[11px] text-neutral-500">
          <span class="flex items-center gap-1.5">
            {locale.t("generation.novelai.local.pass_order")}
            <InfoTip text={locale.t("generation.novelai.local.pass_order_tip")} />
          </span>
          <select
            class="mt-1 w-full px-2 py-1 text-xs rounded-md bg-neutral-950 border border-neutral-800 text-neutral-200 focus:outline-none focus:border-indigo-600"
            value={nai.local_pass_order}
            onchange={(e) =>
              generation.updateNovelAiSettings({
                local_pass_order: e.currentTarget.value as "refine_then_faces" | "faces_then_refine",
              })}
          >
            <option value="refine_then_faces">{locale.t("generation.novelai.local.order_refine_then_faces")}</option>
            <option value="faces_then_refine">{locale.t("generation.novelai.local.order_faces_then_refine")}</option>
          </select>
        </div>
      {/if}
    {/if}

    {#if nai.face_detail.enabled}
      <label class="flex items-center gap-2 text-xs text-neutral-300">
        <input
          type="checkbox"
          class="accent-indigo-500"
          checked={nai.save_pre_face_detail}
          onchange={(e) =>
            generation.updateNovelAiSettings({ save_pre_face_detail: e.currentTarget.checked })}
        />
        {locale.t("generation.novelai.local.save_pre_face_detail")}
        <InfoTip text={locale.t("generation.novelai.local.save_pre_face_detail_tip")} />
      </label>
    {/if}
  </div>
</div>
