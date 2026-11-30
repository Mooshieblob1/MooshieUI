<script lang="ts">
  import { tagger } from "../../stores/tagger.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import type { CategoryThresholds } from "../../types/index.js";

  const ALL_CATEGORIES: Array<{ key: keyof CategoryThresholds; labelKey: string }> = [
    { key: "general", labelKey: "tagger.cat.general" },
    { key: "character", labelKey: "tagger.cat.character" },
    { key: "copyright", labelKey: "tagger.cat.copyright" },
    { key: "artist", labelKey: "tagger.cat.artist" },
    { key: "meta", labelKey: "tagger.cat.meta" },
    { key: "rating", labelKey: "tagger.cat.rating" },
  ];

  const visibleCategories = $derived.by(() => {
    const supported = tagger.activeModel?.supported_categories;
    if (!supported || supported.length === 0) {
      return ALL_CATEGORIES.filter((c) => ["general", "character", "rating"].includes(c.key));
    }
    return ALL_CATEGORIES.filter((c) => supported.includes(c.key));
  });

  function updateThreshold(key: keyof CategoryThresholds, value: number) {
    tagger.thresholds = { ...tagger.thresholds, [key]: value };
    tagger.savePrefs();
  }
</script>

<div class="space-y-4">
  <!-- Thresholds Header -->
  <div class="space-y-2.5 pt-2 border-t border-neutral-800">
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center rounded-lg border border-neutral-800 bg-neutral-950 p-0.5 text-[11px]">
        <button
          type="button"
          onclick={() => { tagger.simpleMode = true; tagger.savePrefs(); }}
          class="rounded-md px-2.5 py-1 font-medium transition-colors cursor-pointer {tagger.simpleMode
            ? 'bg-neutral-800 text-neutral-100'
            : 'text-neutral-400 hover:text-neutral-200'}"
        >{locale.t("tagger.thresholds_simple")}</button>
        <button
          type="button"
          onclick={() => { tagger.simpleMode = false; tagger.savePrefs(); }}
          class="rounded-md px-2.5 py-1 font-medium transition-colors cursor-pointer {!tagger.simpleMode
            ? 'bg-neutral-800 text-neutral-100'
            : 'text-neutral-400 hover:text-neutral-200'}"
        >{locale.t("tagger.thresholds_advanced")}</button>
      </div>
      <button
        type="button"
        onclick={() => tagger.resetThresholds()}
        class="text-[11px] text-neutral-400 hover:text-neutral-200 underline cursor-pointer"
      >{locale.t("common.reset")}</button>
    </div>

    <label class="flex items-center gap-2 text-xs text-neutral-300 cursor-pointer">
      <input
        type="checkbox"
        bind:checked={tagger.keepThresholds}
        onchange={() => tagger.savePrefs()}
        class="accent-indigo-500 rounded"
      />
      <span>{locale.t("tagger.keep_thresholds")}</span>
      <InfoTip text={locale.t("tagger.keep_thresholds_tip")} />
    </label>

    {#if tagger.simpleMode}
      <div>
        <div class="flex items-center justify-between text-xs text-neutral-300 mb-1">
          <span>{locale.t("tagger.cat.general")}</span>
          <span class="font-mono text-neutral-200">{locale.formatDecimal(tagger.thresholds.general, 2)}</span>
        </div>
        <input
          type="range"
          value={tagger.thresholds.general}
          oninput={(e) => updateThreshold("general", parseFloat((e.target as HTMLInputElement).value))}
          min="0.05"
          max="0.95"
          step="0.01"
          class="w-full accent-indigo-500"
        />
      </div>
    {:else}
      <div class="space-y-2.5">
        {#each visibleCategories as cat (cat.key)}
          {@const val = tagger.thresholds[cat.key]}
          {@const minVal = cat.key === "rating" ? 0 : 0.05}
          <div>
            <div class="flex items-center justify-between text-xs text-neutral-300 mb-0.5">
              <span>{locale.t(cat.labelKey)}</span>
              <span class="font-mono text-neutral-200">
                {cat.key === "rating" && val === 0 ? locale.t("tagger.rating_all") : locale.formatDecimal(val, 2)}
              </span>
            </div>
            <input
              type="range"
              value={val}
              oninput={(e) => updateThreshold(cat.key, parseFloat((e.target as HTMLInputElement).value))}
              min={minVal}
              max="0.95"
              step="0.01"
              class="w-full accent-indigo-500"
            />
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Output Formatting Options -->
  <div class="space-y-2 pt-3 border-t border-neutral-800">
    <span class="block text-xs font-semibold uppercase tracking-wider text-neutral-400">
      {locale.t("tagger.formatting_section")}
    </span>

    <label class="flex items-center justify-between gap-2 text-xs text-neutral-300 cursor-pointer">
      <span class="flex items-center">
        {locale.t("tagger.booru_format")}
        <InfoTip text={locale.t("tagger.booru_format_tip")} />
      </span>
      <input
        type="checkbox"
        bind:checked={tagger.booruFormat}
        onchange={() => tagger.savePrefs()}
        class="accent-indigo-500 rounded"
      />
    </label>

    <label class="flex items-center justify-between gap-2 text-xs cursor-pointer {tagger.booruFormat ? 'text-neutral-600' : 'text-neutral-300'}">
      <span>{locale.t("tagger.remove_underscores")}</span>
      <input
        type="checkbox"
        bind:checked={tagger.removeUnderscores}
        disabled={tagger.booruFormat}
        onchange={() => tagger.savePrefs()}
        class="accent-indigo-500 rounded"
      />
    </label>

    <label class="flex items-center justify-between gap-2 text-xs cursor-pointer {tagger.booruFormat ? 'text-neutral-600' : 'text-neutral-300'}">
      <span>{locale.t("tagger.escape_parens")}</span>
      <input
        type="checkbox"
        bind:checked={tagger.useEscape}
        disabled={tagger.booruFormat}
        onchange={() => tagger.savePrefs()}
        class="accent-indigo-500 rounded"
      />
    </label>

    <label class="flex items-center justify-between gap-2 text-xs cursor-pointer {tagger.booruFormat ? 'text-neutral-600' : 'text-neutral-300'}">
      <span>{locale.t("tagger.include_scores")}</span>
      <input
        type="checkbox"
        bind:checked={tagger.includeRanks}
        disabled={tagger.booruFormat}
        onchange={() => tagger.savePrefs()}
        class="accent-indigo-500 rounded"
      />
    </label>

    <label class="flex items-center justify-between gap-2 text-xs text-neutral-300 cursor-pointer">
      <span>{locale.t("tagger.randomize_order")}</span>
      <input
        type="checkbox"
        bind:checked={tagger.randomize}
        onchange={() => tagger.savePrefs()}
        class="accent-indigo-500 rounded"
      />
    </label>

    <label class="flex items-center justify-between gap-2 text-xs text-neutral-300 cursor-pointer">
      <span class="flex items-center">
        {locale.t("tagger.auto_detect_artists")}
        <InfoTip text={locale.t("tagger.auto_detect_artists_tip")} />
      </span>
      <input
        type="checkbox"
        bind:checked={tagger.autoDetectArtists}
        onchange={() => tagger.savePrefs()}
        class="accent-purple-500 rounded"
      />
    </label>

    <div class="flex items-center justify-between gap-2 pt-1">
      <label for="tagger-max-tags" class="flex items-center text-xs text-neutral-300">
        {locale.t("tagger.max_tags")}
        <InfoTip text={locale.t("tagger.max_tags_tip")} />
      </label>
      <input
        id="tagger-max-tags"
        type="number"
        min="0"
        max="500"
        bind:value={tagger.maxTags}
        onchange={() => {
          tagger.maxTags = Math.max(0, Number(tagger.maxTags) || 0);
          tagger.savePrefs();
        }}
        class="w-20 rounded-lg border border-neutral-700 bg-neutral-950 px-2 py-1 text-right text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
      />
    </div>
  </div>

  <!-- Whitelist / Blacklist -->
  <div class="space-y-2.5 pt-3 border-t border-neutral-800">
    <div>
      <label for="tagger-whitelist" class="flex items-center text-xs text-neutral-300 mb-1">
        {locale.t("tagger.whitelist")}
        <InfoTip text={locale.t("tagger.whitelist_tip")} />
      </label>
      <input
        id="tagger-whitelist"
        type="text"
        bind:value={tagger.whitelist}
        oninput={() => tagger.savePrefs()}
        placeholder={locale.t("tagger.tag_list_placeholder")}
        class="w-full rounded-lg border border-neutral-700 bg-neutral-950 px-2.5 py-1.5 text-xs text-neutral-100 placeholder:text-neutral-600 focus:border-indigo-500 focus:outline-none"
      />
    </div>

    <div>
      <label for="tagger-blacklist" class="flex items-center text-xs text-neutral-300 mb-1">
        {locale.t("tagger.blacklist")}
        <InfoTip text={locale.t("tagger.blacklist_tip")} />
      </label>
      <input
        id="tagger-blacklist"
        type="text"
        bind:value={tagger.blacklist}
        oninput={() => tagger.savePrefs()}
        placeholder={locale.t("tagger.tag_list_placeholder")}
        class="w-full rounded-lg border border-neutral-700 bg-neutral-950 px-2.5 py-1.5 text-xs text-neutral-100 placeholder:text-neutral-600 focus:border-indigo-500 focus:outline-none"
      />
    </div>
  </div>
</div>
