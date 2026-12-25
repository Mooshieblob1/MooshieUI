<script lang="ts">
  import { stripPromptComments } from "../../utils/promptComments.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { artistFavourites } from "../../artist-gallery/favourites.svelte.js";
  import { detectArtistsInPrompt } from "../../artist-gallery/detection.js";
  import { styles } from "../../stores/styles.svelte.js";
  import { promptPresets } from "../../stores/promptPresets.svelte.js";
  import PromptTextarea from "./PromptTextarea.svelte";
  import ExtraPromptBoxList from "./ExtraPromptBoxList.svelte";
  import AnimaCameraControls from "./AnimaCameraControls.svelte";
  import PromptChunkPicker from "./PromptChunkPicker.svelte";
  import NovelAiTokenBar from "./NovelAiTokenBar.svelte";
  import NovelAiCharacters from "./NovelAiCharacters.svelte";
  import InfoTip from "../ui/InfoTip.svelte";
  import Spinner from "../ui/Spinner.svelte";
  import { portal } from "../../utils/portal.js";
  import { parseScheduledPrompt, hasRegionalTags, hasSchedulingTags } from "../../utils/promptSchedule.js";
  import { hasRandomSyntax, previewRandomPrompt } from "../../utils/randomPrompt.js";
  import { joinPromptBoxes } from "../../utils/promptSanitize.js";
  import { estimatePromptTokens } from "../../utils/promptTokens.js";
  import SegmentRefinementPanel from "./SegmentRefinementPanel.svelte";
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import H3PromptGuide from "../video/H3PromptGuide.svelte";
  import { naiV5Variant } from "../../utils/novelaiModels.js";
  import { enhanceChat } from "../../stores/enhanceChat.svelte.js";
  import { enhanceRecipes } from "../../stores/enhanceRecipes.svelte.js";

  interface Props {
    showHistory?: boolean;
    onOpenRegionalPrompt?: () => void;
  }

  let { showHistory = true, onOpenRegionalPrompt }: Props = $props();

  // NovelAI-style combined prompt view: one box with a Positive/Negative
  // switcher. Persisted (UI layout pref → localStorage, not generation
  // settings); the active tab itself is session-only.
  const COMBINED_KEY = "mooshieui.prompts.combined.v1";
  let combinedMode = $state(localStorage.getItem(COMBINED_KEY) === "true");
  let activeTab = $state<"positive" | "negative">("positive");
  $effect(() => {
    const val = String(combinedMode);
    try { localStorage.setItem(COMBINED_KEY, val); } catch {}
  });

  // H3 reads prose in its own trained section format, not danbooru tags, and it
  // has no regional conditioning to steer. So video mode drops the whole
  // tag-shaped toolbar - quality tags, the region editor, compose, autocomplete -
  // rather than leaving affordances that misfire or do nothing.
  const isVideoMode = $derived(generation.mode === "video");

  const hasPositiveSchedule = $derived(hasSchedulingTags(generation.positivePrompt));
  const regionalPromptingSupported = $derived(generation.supportsRegionalPrompting);
  const hasRegionalPrompting = $derived(
    hasRegionalTags(generation.positivePrompt) || generation.regionalPrompts.length > 0,
  );
  // Mirrors the guard in `toParams()`: the badge must not advertise tags the
  // request will not carry. NovelAI is excluded there, so it is excluded here.
  const qualityTagsSupported = $derived(
    !isVideoMode &&
      !generation.isNovelAi &&
      generation.autoQualityTags &&
      (generation.usesAnimaQualityTags || generation.isIllustrious || generation.isPony || generation.isNanosaur),
  );
  let modifiersOpen = $state(false);
  let modifiersAnchor = $state<HTMLButtonElement | null>(null);
  let modifiersPosition = $state({ top: 0, right: 0 });

  function updateModifiersPosition() {
    if (!modifiersAnchor) return;
    const rect = modifiersAnchor.getBoundingClientRect();
    modifiersPosition = {
      top: rect.bottom + 6,
      right: Math.max(8, window.innerWidth - rect.right),
    };
  }

  function toggleModifiersPopover() {
    if (modifiersOpen) {
      modifiersOpen = false;
      return;
    }
    updateModifiersPosition();
    modifiersOpen = true;
  }
  const hasNegativeSchedule = $derived(hasSchedulingTags(generation.negativePrompt));
  const hasAnySchedule = $derived(hasPositiveSchedule || hasNegativeSchedule);

  // Combined token estimate across the main positive box and any extra boxes,
  // shown as a badge only when extra positive boxes exist. Uses the same
  // chronological concatenation that toParams sends.
  const combinedPositiveTokens = $derived(
    generation.extraPositiveBoxes.length > 0
      ? estimatePromptTokens(
          joinPromptBoxes(
            [generation.positivePrompt, ...generation.extraPositiveBoxes.map((b) => b.content)].map(stripPromptComments),
          ),
        )
      : 0,
  );
  const positiveSegments = $derived(hasPositiveSchedule ? parseScheduledPrompt(generation.positivePrompt).segments : []);
  const negativeSegments = $derived(hasNegativeSchedule ? parseScheduledPrompt(generation.negativePrompt).segments : []);
  let schedulePanelOpen = $state(true);

  // Random alternation syntax indicator
  const hasPositiveRandom = $derived(hasRandomSyntax(generation.positivePrompt));
  const hasNegativeRandom = $derived(hasRandomSyntax(generation.negativePrompt));
  let positivePreviewSeed = $state(Date.now() | 0);
  let negativePreviewSeed = $state((Date.now() | 0) + 1);
  const positivePreview = $derived(hasPositiveRandom ? previewRandomPrompt(generation.positivePrompt, positivePreviewSeed) : "");
  const negativePreview = $derived(hasNegativeRandom ? previewRandomPrompt(generation.negativePrompt, negativePreviewSeed) : "");
  function rerollPositivePreview() { positivePreviewSeed = (Math.random() * 0x100000000) >>> 0; }
  function rerollNegativePreview() { negativePreviewSeed = (Math.random() * 0x100000000) >>> 0; }

  const hasPositivePromptText = $derived(generation.positivePrompt.trim().length > 0);

  // Load the artist index on idle once a non-empty image prompt exists so
  // detected-artist heart pills render even while the bottom panel stays collapsed.
  $effect(() => {
    if (isVideoMode || gallery.artistIndexReady || !hasPositivePromptText) return;
    const manifestUrl = connection.artistGalleryManifestUrl;
    if (!manifestUrl) return;
    const win = typeof window !== "undefined" ? window : null;
    if (win && typeof win.requestIdleCallback === "function") {
      const handle = win.requestIdleCallback(
        () => {
          void gallery.loadArtistIndex(manifestUrl);
        },
        { timeout: 1000 },
      );
      return () => win.cancelIdleCallback(handle);
    }
    const timer = setTimeout(() => {
      void gallery.loadArtistIndex(manifestUrl);
    }, 150);
    return () => clearTimeout(timer);
  });

  /** Artist tags detected in the current positive prompt. */
  const detectedArtists = $derived.by(() => {
    if (!gallery.artistIndexReady || gallery.artistTagIndex.size === 0) return [];
    return detectArtistsInPrompt(generation.positivePrompt, gallery.artistTagIndex);
  });

  const activeModifierCount = $derived(
    styles.activeStyles.length +
      promptPresets.activeEntries.length +
      enhanceRecipes.activeRecipes.length +
      detectedArtists.length +
      (hasPositiveRandom ? 1 : 0),
  );

  $effect(() => {
    if (activeModifierCount === 0 && !qualityTagsSupported) {
      modifiersOpen = false;
    }
  });

  $effect(() => {
    if (!modifiersOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") modifiersOpen = false;
    };
    const onResize = () => updateModifiersPosition();
    document.addEventListener("keydown", onKey);
    window.addEventListener("resize", onResize);
    return () => {
      document.removeEventListener("keydown", onKey);
      window.removeEventListener("resize", onResize);
    };
  });

  const sortedPromptHistory = $derived(
    [...generation.promptHistory].sort((a, b) => {
      if (a.favorite !== b.favorite) return a.favorite ? -1 : 1;
      return b.createdAt - a.createdAt;
    }).slice(0, 12)
  );
  let historySectionOpen = $state(true);

  function historyLabel(ts: number): string {
    return new Date(ts).toLocaleString(locale.intlTag, {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });
  }

  let _pendingAction = $state<"enhance" | "enhance_h3" | "enhance_nai" | null>(null);

  // V5 wants a natural language scene body and structured character boxes, which
  // is the opposite of what the danbooru enhance produces. V4.5 and V4 keep the
  // existing path, so this is a variant check and not an isNovelAi check.
  const naiVariant = $derived(naiV5Variant(generation.checkpoint));
  const isNaiV5 = $derived(!isVideoMode && generation.isNovelAi && naiVariant !== null);

  /**
   * Every Enhance opens the same chat window, on the conversation for the
   * current model (V5, video, or every other image model).
   */
  function onEnhanceClick() {
    const action = isVideoMode ? "enhance_h3" : isNaiV5 ? "enhance_nai" : "enhance";
    if (!promptAssistant.isAvailable) {
      _pendingAction = action;
      promptAssistant.openSetupModal("choose", onSetupInstalled);
      return;
    }
    enhanceChat.openChat();
  }

  function onSetupInstalled() {
    const action = _pendingAction;
    _pendingAction = null;
    if (action) enhanceChat.openChat();
  }

</script>

<div class="space-y-2">
  {#if generation.stylePresetsEnabled}
    <div>
      <label class="block text-xs text-neutral-400 mb-1">{locale.t('generation.prompts.style_preset')}<InfoTip text={locale.t('generation.prompts.style_preset_tip')} /></label>
      <select
        bind:value={generation.stylePreset}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
      >
        {#each generation.stylePresetOptions as preset (preset.id)}
          <option value={preset.id}>{preset.label}</option>
        {/each}
      </select>
    </div>
  {/if}

  <div>
    <div class="flex items-center justify-between gap-2 mb-1">
      <div class="flex items-center gap-1.5 shrink-0">
        {#if combinedMode}
          <div class="flex gap-1 bg-neutral-900 rounded-lg p-1">
            <button
              type="button"
              class="px-2.5 py-0.5 text-xs rounded-md transition-colors {activeTab === 'positive' ? 'bg-neutral-700 text-white' : 'text-neutral-400 hover:text-neutral-200'}"
              onclick={() => (activeTab = 'positive')}
            >{locale.t('generation.prompts.tab_positive')}</button>
            <button
              type="button"
              class="inline-flex items-center gap-1 px-2.5 py-0.5 text-xs rounded-md transition-colors {activeTab === 'negative' ? 'bg-neutral-700 text-white' : 'text-neutral-400 hover:text-neutral-200'}"
              onclick={() => (activeTab = 'negative')}
            >
              {locale.t('generation.prompts.tab_negative')}
              {#if generation.disablesNegativePrompt}
                <span class="inline-block h-1.5 w-1.5 rounded-full bg-amber-400" aria-hidden="true" title={locale.t('generation.prompts.negative_disabled_for_model')}></span>
              {/if}
            </button>
          </div>
        {:else}
          <label class="text-xs text-neutral-400">{locale.t('generation.prompts.positive')}<InfoTip text={locale.t('generation.prompts.positive_tip')} /></label>
        {/if}
      </div>
      <div class="flex items-center justify-end gap-2 flex-wrap min-w-0">
      {#if combinedPositiveTokens > 0}
        <span
          class="shrink-0 text-[10px] text-neutral-500 tabular-nums"
          title={locale.t('generation.prompts.extra_box_combined_tip')}
        >{locale.t('generation.prompts.extra_box_combined_tokens', { count: String(combinedPositiveTokens) })}</span>
      {/if}
      {#if activeModifierCount > 0}
        <button
          bind:this={modifiersAnchor}
          type="button"
          onclick={toggleModifiersPopover}
          aria-haspopup="dialog"
          aria-expanded={modifiersOpen}
          class="shrink-0 inline-flex items-center gap-1 rounded-full border border-neutral-700 bg-neutral-800/80 px-2 py-0.5 text-[10px] text-neutral-200 hover:border-neutral-500 transition-colors"
          title={locale.t('generation.prompts.active_modifiers_title')}
        >
          <span>{locale.t('generation.prompts.active_modifiers')}</span>
          <span class="font-mono tabular-nums text-neutral-400">{activeModifierCount}</span>
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3 text-neutral-400 transition-transform {modifiersOpen ? 'rotate-180' : ''}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="6 9 12 15 18 9"/></svg>
        </button>
      {:else if qualityTagsSupported}
        <span class="shrink-0 text-[10px] text-neutral-500">{locale.t('generation.prompts.quality_applied')}</span>
      {/if}
      {#if combinedMode && activeTab === "negative"}
        {@render combineToggle()}
      {/if}
      </div>
    </div>
    {#if combinedMode && activeTab === "negative"}
      {@render negativeFields()}
    {:else}
    <div class="mb-1 flex items-center justify-between gap-1">
      <div class="flex items-center gap-1">
        <!-- One Enhance button, three conversations, all in the Enhance chat.
             The image one grounds on danbooru tags, which is exactly wrong for
             H3 prose, so video mode swaps it out rather than offering both. -->
        <button
          class="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] text-neutral-300 hover:bg-neutral-800 hover:text-neutral-100 disabled:opacity-40 transition-colors"
          title={isVideoMode
            ? locale.t("prompt_assistant.enhance_h3_tooltip")
            : isNaiV5
              ? locale.t("prompt_assistant.enhance_nai_tooltip")
              : locale.t("prompt_assistant.enhance_tooltip")}
          onclick={onEnhanceClick}
        >
          {#if enhanceChat.busy}
            <Spinner size="w-3 h-3" />
          {:else}
            ✨
          {/if}
          {isVideoMode
            ? locale.t("prompt_assistant.enhance_h3")
            : isNaiV5
              ? locale.t("prompt_assistant.enhance_nai")
              : locale.t("prompt_assistant.enhance")}
        </button>
        {#if enhanceChat.showUndo}
          <!-- One pill for every Enhance flow: the V5 undo restores the
               character boxes too, so its label says so. -->
          <button
            class="rounded-md px-1.5 py-0.5 text-[11px] text-indigo-400 hover:bg-neutral-800 hover:text-indigo-300 transition-colors"
            onclick={() => enhanceChat.undo()}
          >
            ↩ {enhanceChat.undoFlow === "nai"
              ? locale.t("prompt_assistant.nai_undo")
              : locale.t("prompt_assistant.undo")}
          </button>
        {/if}
        {#if promptAssistant.stage === "loading_model"}
          <span class="text-[10px] text-neutral-400">{locale.t("prompt_assistant.loading_model")}</span>
        {/if}
      </div>
      <div class="flex items-center gap-1">
        {#if !isVideoMode}
          <button
            type="button"
            class="rounded-md px-1.5 py-0.5 text-[11px] transition-colors {enhanceRecipes.activeIds.length > 0
              ? 'bg-indigo-500/15 text-indigo-300 hover:bg-indigo-500/25'
              : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100'}"
            title={locale.t("prompt_assistant.recipe_manage_tip")}
            onclick={() => enhanceChat.openRecipesWindow()}
          >
            ⚗ {locale.t("prompt_assistant.recipe_button")}{#if enhanceRecipes.activeIds.length > 0} ({enhanceRecipes.activeIds.length}){/if}
          </button>
          <PromptChunkPicker />
        {/if}
        <!-- NovelAI has no regional conditioning at all, so the button is gone
             there rather than shown disabled with an "unsupported" toast. -->
        {#if !isVideoMode && !generation.isNovelAi}
          <button
            type="button"
            disabled={!regionalPromptingSupported}
            onclick={() => {
              if (!regionalPromptingSupported) {
                gallery.showToast(locale.t("generation.regional.unsupported"), "warning");
                return;
              }
              onOpenRegionalPrompt?.();
            }}
            class="rounded-md px-1.5 py-0.5 text-[11px] transition-colors disabled:cursor-not-allowed {regionalPromptingSupported
              ? generation.regionalPrompts.length > 0
                ? 'bg-indigo-500/15 text-indigo-300 hover:bg-indigo-500/25'
                : 'text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100'
              : 'text-neutral-600'}"
            title={!regionalPromptingSupported ? locale.t("generation.regional.unsupported") : undefined}
          >
            {locale.t("generation.regional.button", { count: String(generation.regionalPrompts.length) })}
          </button>
        {/if}
        {@render combineToggle()}
      </div>
    </div>
    <PromptTextarea
      bind:value={generation.positivePrompt}
      placeholder={generation.isAnima ? locale.t("generation.prompts.positive_placeholder_anima") : locale.t("generation.prompts.positive_placeholder")}
      rows={4}
      minHeight="min-h-25"
      storageKey="mooshieui.promptHeight.positive"
      tagAssist={!isVideoMode}
      highlightLoraWords={true}
    />
    {#if generation.isNovelAi}
      <NovelAiTokenBar side="positive" />
    {/if}
    {#if generation.isNovelAi && generation.supportsNovelAiTransparency}
      <label class="mt-1 flex items-center gap-2 text-xs text-neutral-300">
        <input
          type="checkbox"
          class="accent-indigo-500"
          checked={generation.novelaiSettings.transparent_background}
          onchange={(e) =>
            generation.updateNovelAiSettings({ transparent_background: e.currentTarget.checked })}
        />
        {locale.t("generation.novelai.advanced.transparent_background")}
        <InfoTip text={locale.t("generation.novelai.advanced.transparent_background_desc")} />
      </label>
    {/if}
    {#if !isVideoMode && !generation.isNovelAi && hasRegionalPrompting && !regionalPromptingSupported}
      <p class="mt-1 text-[10px] text-amber-300">
        {locale.t("generation.regional.unsupported")}
      </p>
    {/if}
    <ExtraPromptBoxList side="positive" />
    {/if}
  </div>

  {#snippet combineToggle()}
    <button
      type="button"
      onclick={() => (combinedMode = !combinedMode)}
      class="shrink-0 text-neutral-400 hover:text-neutral-200 transition-colors p-0.5"
      title={combinedMode ? locale.t('generation.prompts.combined_mode_split') : locale.t('generation.prompts.combined_mode_toggle')}
      aria-label={combinedMode ? locale.t('generation.prompts.combined_mode_split') : locale.t('generation.prompts.combined_mode_toggle')}
    >
      <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><line x1="12" y1="4" x2="12" y2="20"/></svg>
    </button>
  {/snippet}

  {#snippet negativeFields()}
  <div class="transition-opacity {generation.disablesNegativePrompt ? 'opacity-40 pointer-events-none' : ''}">
    <div class="flex items-center justify-between mb-1">
      <label class="text-xs text-neutral-400">
        {locale.t('generation.prompts.negative')}<InfoTip text={locale.t('generation.prompts.negative_tip')} />
        {#if generation.disablesNegativePrompt}
          <span class="ml-1 text-[10px] text-amber-400">({locale.t('generation.prompts.negative_disabled_for_model')})</span>
        {/if}
      </label>
      {#if hasNegativeRandom}
        <button
          type="button"
          onclick={rerollNegativePreview}
          class="shrink-0 inline-flex items-center gap-1 rounded-full border border-neutral-700 bg-neutral-800/70 text-neutral-300 hover:border-neutral-500 px-2 py-0.5 text-[10px] transition-colors"
          title={locale.t('generation.prompts.random_preview_title', { preview: negativePreview })}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="2" y="2" width="20" height="20" rx="3"/>
            <circle cx="8.5" cy="8.5" r="1.3" fill="currentColor" stroke="none"/>
            <circle cx="15.5" cy="8.5" r="1.3" fill="currentColor" stroke="none"/>
            <circle cx="12" cy="12" r="1.3" fill="currentColor" stroke="none"/>
            <circle cx="8.5" cy="15.5" r="1.3" fill="currentColor" stroke="none"/>
            <circle cx="15.5" cy="15.5" r="1.3" fill="currentColor" stroke="none"/>
          </svg>
          {locale.t('generation.prompts.random_indicator')}
        </button>
      {/if}
    </div>
    <PromptTextarea
      bind:value={generation.negativePrompt}
      placeholder={locale.t('generation.prompts.negative_placeholder')}
      rows={3}
      minHeight="min-h-18"
      storageKey="mooshieui.promptHeight.negative"
      tagAssist={!isVideoMode}
      suggestLoraKeywords={false}
    />
    {#if generation.isNovelAi}
      <NovelAiTokenBar side="negative" />
    {/if}
    <ExtraPromptBoxList side="negative" />
  </div>
  {/snippet}

  {#if generation.isNovelAi}
    <div class="border-t border-neutral-800 pt-2">
      <NovelAiCharacters />
    </div>
  {/if}

  {#if !combinedMode}
    {@render negativeFields()}
  {/if}

  {#if generation.supportsAnimaCamera}
    <AnimaCameraControls />
  {/if}

  {#if hasAnySchedule}
    <div class="rounded-lg border border-neutral-800 bg-neutral-900/50 p-2.5 space-y-2">
      <button
        class="w-full text-left flex items-center justify-between text-xs text-neutral-400 hover:text-neutral-200 transition-colors"
        onclick={() => (schedulePanelOpen = !schedulePanelOpen)}
      >
        <span class="flex items-center gap-1.5">
          <span class="inline-block w-2 h-2 rounded-full bg-amber-400/60"></span>
          {locale.t('generation.prompts.scheduling')}
          <span class="text-[10px] text-neutral-500">({locale.t('generation.prompts.scheduling_segments', { count: String(positiveSegments.length + negativeSegments.length) })})</span>
        </span>
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5 transition-transform {schedulePanelOpen ? '' : '-rotate-90'}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
      </button>
      {#if schedulePanelOpen}
        <div class="space-y-1.5">
          {#each positiveSegments as seg, i}
            <div class="flex items-center gap-2 rounded border border-amber-400/20 bg-amber-400/5 px-2 py-1.5">
              <span class="text-[10px] text-amber-300 shrink-0">+{i + 1}</span>
              <div class="flex-1 min-w-0">
                <p class="text-[11px] text-neutral-200 truncate">{seg.text}</p>
                <div class="mt-1 h-1.5 w-full rounded-full bg-neutral-800 overflow-hidden">
                  <div
                    class="h-full rounded-full bg-amber-400/50"
                    style="margin-left: {seg.start * 100}%; width: {(seg.end - seg.start) * 100}%;"
                  ></div>
                </div>
              </div>
              <span class="text-[10px] text-neutral-500 shrink-0">{Math.round(seg.start * 100)}%–{Math.round(seg.end * 100)}%</span>
            </div>
          {/each}
          {#each negativeSegments as seg, i}
            <div class="flex items-center gap-2 rounded border border-amber-400/20 bg-amber-400/5 px-2 py-1.5">
              <span class="text-[10px] text-amber-300 shrink-0">-{i + 1}</span>
              <div class="flex-1 min-w-0">
                <p class="text-[11px] text-neutral-200 truncate">{seg.text}</p>
                <div class="mt-1 h-1.5 w-full rounded-full bg-neutral-800 overflow-hidden">
                  <div
                    class="h-full rounded-full bg-amber-400/50"
                    style="margin-left: {seg.start * 100}%; width: {(seg.end - seg.start) * 100}%;"
                  ></div>
                </div>
              </div>
              <span class="text-[10px] text-neutral-500 shrink-0">{Math.round(seg.start * 100)}%–{Math.round(seg.end * 100)}%</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  <SegmentRefinementPanel />

  {#if isVideoMode && generation.videoEngine === "minimax_h3"}
    <H3PromptGuide />
  {/if}

  {#if showHistory && sortedPromptHistory.length > 0}
    <div class="rounded-lg border border-neutral-800 bg-neutral-900/50 p-2.5 space-y-2">
      <div class="flex items-center justify-between">
        <button
          class="w-full text-left flex items-center justify-between text-xs text-neutral-400 hover:text-neutral-200 transition-colors"
          onclick={() => (historySectionOpen = !historySectionOpen)}
          title={historySectionOpen ? locale.t('generation.prompts.history_collapse_title') : locale.t('generation.prompts.history_expand_title')}
        >
          <span>{locale.t('generation.prompts.history')}<InfoTip text={locale.t('generation.prompts.history_tip')} /></span>
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5 transition-transform {historySectionOpen ? '' : '-rotate-90'}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
        </button>
      </div>
      {#if historySectionOpen}
        <div class="space-y-1.5 max-h-56 overflow-y-auto pr-1">
          {#each sortedPromptHistory as entry}
            <div class="rounded border border-neutral-800 bg-neutral-900/80 p-2">
              <button
                class="w-full text-left"
                onclick={() => generation.applyPromptHistoryEntry(entry.id)}
                title={locale.t('bottom_panel.load_prompt')}
              >
                <p class="text-[11px] text-neutral-200 max-h-8 overflow-hidden">{entry.positivePrompt || locale.t('bottom_panel.empty_prompt')}</p>
                {#if entry.negativePrompt}
                  <p class="text-[10px] text-neutral-500 mt-0.5 whitespace-nowrap overflow-hidden text-ellipsis">{locale.t('bottom_panel.neg_prefix')} {entry.negativePrompt}</p>
                {/if}
              </button>
              <div class="mt-1.5 flex items-center justify-between gap-2">
                <span class="text-[10px] text-neutral-500">{historyLabel(entry.createdAt)}</span>
                <div class="flex items-center gap-1">
                  <button
                    class="px-1.5 py-0.5 text-[10px] rounded border transition-colors {entry.favorite ? 'border-amber-500 text-amber-300 bg-amber-500/10' : 'border-neutral-700 text-neutral-400 hover:border-neutral-500 hover:text-neutral-300'}"
                    onclick={() => generation.togglePromptFavorite(entry.id)}
                    title={entry.favorite ? locale.t('bottom_panel.unfavorite') : locale.t('bottom_panel.favorite')}
                  >
                    ★
                  </button>
                  <button
                    class="px-1.5 py-0.5 text-[10px] rounded border border-neutral-700 text-neutral-400 hover:border-red-500 hover:text-red-300 transition-colors"
                    onclick={() => generation.removePromptHistoryEntry(entry.id)}
                    title={locale.t('common.remove')}
                  >
                    {locale.t('common.remove')}
                  </button>
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

{#if modifiersOpen}
  <div use:portal class="fixed inset-0 z-200" role="presentation">
    <button
      type="button"
      class="absolute inset-0 h-full w-full cursor-default"
      tabindex="-1"
      aria-label={locale.t("common.close")}
      onclick={() => (modifiersOpen = false)}
    ></button>
    <div
      class="absolute flex max-h-72 w-72 max-w-[calc(100vw-1rem)] flex-col rounded-xl border border-neutral-700 bg-neutral-900 p-2.5 shadow-2xl shadow-black/40"
      style="top: {modifiersPosition.top}px; right: {modifiersPosition.right}px"
      role="dialog"
      aria-label={locale.t("generation.prompts.active_modifiers_title")}
    >
      <div class="mb-2 flex items-center justify-between gap-2 px-0.5">
        <span class="text-xs font-semibold text-neutral-200">{locale.t("generation.prompts.active_modifiers_title")}</span>
        {#if qualityTagsSupported}
          <span class="text-[10px] text-neutral-500">{locale.t("generation.prompts.quality_applied")}</span>
        {/if}
      </div>
      <div class="min-h-0 flex-1 overflow-y-auto space-y-1">
        {#if hasPositiveRandom}
          <button
            type="button"
            onclick={rerollPositivePreview}
            class="w-full flex items-center justify-between gap-2 rounded-md border border-neutral-800 bg-neutral-950/60 px-2 py-1 text-left text-[11px] text-neutral-200 hover:border-neutral-600 transition-colors"
            title={locale.t("generation.prompts.random_preview_title", { preview: positivePreview })}
          >
            <span class="inline-flex items-center gap-1.5 min-w-0">
              <span aria-hidden="true">🎲</span>
              <span class="truncate">{locale.t("generation.prompts.random_indicator")}</span>
            </span>
            <span class="text-[10px] text-neutral-500 shrink-0">↻</span>
          </button>
        {/if}
        {#each styles.activeStyles as activeStyle (activeStyle.id)}
          <button
            type="button"
            onclick={() => styles.deactivate(activeStyle.id)}
            class="w-full flex items-center justify-between gap-2 rounded-md border border-neutral-800 bg-neutral-950/60 px-2 py-1 text-left text-[11px] text-neutral-200 hover:border-red-500/40 hover:text-red-200 transition-colors"
            title={locale.t("generation.prompts.style_deactivate_title", { count: activeStyle.artists.length, weight: locale.formatDecimal(activeStyle.overallWeight, 2) })}
            aria-label={locale.t("generation.prompts.style_deactivate_aria", { name: activeStyle.name })}
          >
            <span class="inline-flex items-center gap-1.5 min-w-0">
              {#if activeStyle.thumbnail}
                <img src={activeStyle.thumbnail} alt="" class="h-3.5 w-3.5 shrink-0 rounded-sm object-cover" />
              {:else}
                <span aria-hidden="true">✦</span>
              {/if}
              <span class="truncate">{activeStyle.name}</span>
              {#if activeStyle.negative.trim()}
                <span class="shrink-0 rounded px-1 text-[9px] bg-red-500/15 text-red-300" title={locale.t("prompt_uc.pill_title", { tags: activeStyle.negative.trim() })}>{locale.t("prompt_uc.label")}</span>
              {/if}
            </span>
            <span class="font-mono text-[10px] text-neutral-400 shrink-0">×{locale.formatDecimal(activeStyle.overallWeight, 2)} · ×</span>
          </button>
        {/each}
        {#each promptPresets.activeEntries as entry (entry.preset.id)}
          {@const icon = entry.mode === "prepend" ? "↑" : entry.mode === "append" ? "↓" : entry.mode === "wildcard_ordered" ? "1→" : "🎲"}
          {@const modeLabel = entry.mode === "wildcard_ordered" ? locale.t("generation.prompts.preset_mode_wildcard_ordered") : entry.mode}
          <button
            type="button"
            onclick={() => promptPresets.deactivate(entry.preset.id)}
            class="w-full flex items-center justify-between gap-2 rounded-md border border-neutral-800 bg-neutral-950/60 px-2 py-1 text-left text-[11px] text-neutral-200 hover:border-red-500/40 hover:text-red-200 transition-colors"
            title={locale.t("generation.prompts.preset_deactivate_title", { mode: modeLabel })}
            aria-label={locale.t("generation.prompts.preset_deactivate_aria", { name: entry.preset.name })}
          >
            <span class="inline-flex items-center gap-1.5 min-w-0">
              <span aria-hidden="true">⚡</span>
              <span class="truncate">{entry.preset.name}</span>
              {#if entry.preset.negative.trim()}
                <span class="shrink-0 rounded px-1 text-[9px] bg-red-500/15 text-red-300" title={locale.t("prompt_uc.pill_title", { tags: entry.preset.negative.trim() })}>{locale.t("prompt_uc.label")}</span>
              {/if}
            </span>
            <span class="font-mono text-[10px] text-neutral-400 shrink-0">{icon} · ×</span>
          </button>
        {/each}
        {#each enhanceRecipes.activeRecipes as recipe (recipe.id)}
          {@const modeLabel = locale.t(recipe.applyMode === "ai" ? "prompt_assistant.recipe_mode_ai" : "prompt_assistant.recipe_mode_tags")}
          <button
            type="button"
            onclick={() => enhanceRecipes.toggleActive(recipe.id)}
            class="w-full flex items-center justify-between gap-2 rounded-md border border-neutral-800 bg-neutral-950/60 px-2 py-1 text-left text-[11px] text-neutral-200 hover:border-red-500/40 hover:text-red-200 transition-colors"
            title={locale.t("prompt_assistant.recipe_deactivate_tip", { mode: modeLabel })}
            aria-label={recipe.name}
          >
            <span class="inline-flex items-center gap-1.5 min-w-0">
              <span aria-hidden="true">⚗</span>
              <span class="truncate">{recipe.name}</span>
              {#if recipe.avoid.trim()}
                <span class="shrink-0 rounded px-1 text-[9px] bg-red-500/15 text-red-300" title={locale.t("prompt_uc.pill_title", { tags: recipe.avoid.trim() })}>{locale.t("prompt_uc.label")}</span>
              {/if}
            </span>
            <span class="font-mono text-[10px] text-neutral-400 shrink-0">{modeLabel} · ×</span>
          </button>
        {/each}
        {#each detectedArtists as hit (hit.slug)}
          {@const isFav = artistFavourites.isFavourite(hit.slug)}
          {@const favCat = artistFavourites.categoryOf(hit.slug)}
          {@const displayName = hit.tag.replace(/^@/, "").replace(/\\([()\[\]])/g, "$1")}
          <button
            type="button"
            onclick={() => artistFavourites.toggle(hit.slug)}
            class="w-full flex items-center justify-between gap-2 rounded-md border border-neutral-800 bg-neutral-950/60 px-2 py-1 text-left text-[11px] transition-colors {isFav ? 'text-red-300 hover:bg-red-500/10' : 'text-neutral-300 hover:border-neutral-600'}"
            title={isFav ? locale.t("generation.prompts.favourite_remove_title", { tag: hit.tag }) : locale.t("generation.prompts.favourite_add_title", { tag: hit.tag })}
            aria-label={isFav ? locale.t("generation.prompts.favourite_remove_aria", { name: displayName }) : locale.t("generation.prompts.favourite_add_aria", { name: displayName })}
          >
            <span class="inline-flex items-center gap-1.5 min-w-0 font-mono">
              {#if favCat}
                <span class="h-2 w-2 shrink-0 rounded-full border border-black/20" style="background-color: {favCat.color}" aria-hidden="true"></span>
              {/if}
              <span class="truncate">@{displayName}</span>
            </span>
            <span class="shrink-0">{isFav ? "♥" : "♡"}</span>
          </button>
        {/each}
      </div>
    </div>
  </div>
{/if}
