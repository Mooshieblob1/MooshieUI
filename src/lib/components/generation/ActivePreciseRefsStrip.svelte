<script lang="ts">
  import { generation } from "../../stores/generation.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { savedCharacters } from "../../stores/savedCharacters.svelte.js";
  import { cancelActiveStitchPr } from "../../utils/enhanceStitchPr.js";
  import {
    describeActiveNovelAiDirectorReferences,
    formatActivePreciseRefTargets,
  } from "../../utils/characterPreciseRefLogic.js";
  import { PRECISE_REFERENCE_COST } from "../../utils/novelaiCost.js";
  import { novelAiBase64ToSrc } from "../../utils/novelaiImage.js";
  import { NAI_REF_CHARACTER, novelAiReferenceLabelKey } from "../../utils/novelaiModels.js";
  import { openCreateCharacterSheetModal } from "../../utils/characterFromPreciseRefs.js";
  import { selectActivePreciseRefsForCharacterSheet } from "../../utils/characterFromPreciseRefsLogic.js";
  import Spinner from "../ui/Spinner.svelte";
  import PreciseRefHoverTooltip from "./PreciseRefHoverTooltip.svelte";

  interface Props {
    compact?: boolean;
    onJumpToPreciseRef?: () => void;
  }

  let { compact = false, onJumpToPreciseRef }: Props = $props();

  let hoverAnchor = $state<HTMLElement | null>(null);
  let hoverIndex = $state<number | null>(null);

  const summary = $derived(
    describeActiveNovelAiDirectorReferences(
      generation.isNovelAi ? generation.novelAiModel : null,
      generation.novelaiSettings.director_references,
      generation.isNovelAiInfill,
      savedCharacters.characters,
    ),
  );

  const activeSheetRefs = $derived(
    selectActivePreciseRefsForCharacterSheet(
      generation.isNovelAi ? generation.novelAiModel : null,
      generation.novelaiSettings.director_references,
      generation.novelaiSettings.vibes.length,
    ),
  );

  const canCreateCharacterFromRefs = $derived(
    activeSheetRefs.hasCharacterRef &&
      generation.supportsNovelAiPreciseReference &&
      generation.mode !== "video" &&
      Boolean(generation.checkpoint),
  );

  const targets = $derived(
    formatActivePreciseRefTargets(summary.items, (baseType) =>
      locale.t(novelAiReferenceLabelKey(baseType)),
    ),
  );

  const activeCountByCharId = $derived.by(() => {
    const counts = new Map<string, number>();
    for (const item of summary.items) {
      if (!item.characterId) continue;
      counts.set(item.characterId, (counts.get(item.characterId) ?? 0) + 1);
    }
    return counts;
  });

  const headerTip = $derived(
    summary.count > 0
      ? locale.t("generation.novelai.reference.active_header_tip", {
          count: String(summary.count),
          targets: targets.detailed,
          anlas: String(summary.anlas),
        })
      : "",
  );

  const hoveredItems = $derived(
    hoverIndex === null
      ? []
      : hoverIndex === -1
        ? summary.items
        : summary.items.filter((i) => i.index === hoverIndex),
  );
  const hoverHint = $derived(
    hoverIndex === null ? undefined : locale.t("generation.novelai.reference.hover_click_open"),
  );

  function clearHover() {
    hoverAnchor = null;
    hoverIndex = null;
  }

  const stitchJob = $derived(novelai.stitchPrJob);
  const stitchStatusText = $derived.by(() => {
    if (!stitchJob) return "";
    return stitchJob.phase === "stitching"
      ? locale.t("generation.novelai.reference.stitch_combining")
      : locale.t("generation.novelai.reference.stitch_generating", {
          current: String(stitchJob.current),
          total: String(stitchJob.total),
          name: stitchJob.currentLabel,
        });
  });
</script>

{#if summary.count > 0 || stitchJob}
  {#if compact}
    <div class="mb-1 flex items-center gap-1 overflow-x-auto">
      {#if stitchJob}
        <span class="inline-flex min-w-0 shrink items-center gap-1.5 rounded-full border border-indigo-500/50 bg-indigo-500/15 px-2 py-0.5 text-[10px] font-medium text-indigo-100">
          <Spinner size="w-2.5 h-2.5" />
          <span class="max-w-44 truncate tabular-nums">{stitchStatusText}</span>
          <button
            type="button"
            onclick={() => cancelActiveStitchPr()}
            aria-label={locale.t("common.cancel")}
            title={locale.t("common.cancel")}
            class="shrink-0 text-indigo-200/80 hover:text-white"
          >
            ×
          </button>
        </span>
      {/if}
      {#if summary.count > 0}
        <button
          type="button"
          onclick={() => { clearHover(); onJumpToPreciseRef?.(); }}
          onmouseenter={(e) => { hoverAnchor = e.currentTarget; hoverIndex = -1; }}
          onmouseleave={clearHover}
          onfocusin={(e) => { hoverAnchor = e.currentTarget; hoverIndex = -1; }}
          onfocusout={clearHover}
          aria-label={headerTip}
          class="inline-flex min-w-0 shrink items-center gap-1.5 rounded-full border border-amber-500/50 bg-amber-500/15 px-2 py-0.5 text-[10px] font-medium text-amber-200 hover:bg-amber-500/25 transition-colors"
        >
          <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-amber-400" aria-hidden="true"></span>
          <span class="shrink-0 font-semibold">{locale.t("characters.references.pill_label")}</span>
          <span class="max-w-40 truncate">{targets.short}</span>
          <span class="shrink-0 font-mono text-[9px] text-amber-300">+{summary.anlas}</span>
        </button>
        <button
          type="button"
          onclick={() => { clearHover(); generation.clearNovelAiDirectorReferences(); }}
          title={locale.t("generation.novelai.reference.clear_all")}
          aria-label={locale.t("generation.novelai.reference.clear_all")}
          class="shrink-0 rounded-full border border-amber-500/40 bg-neutral-900/70 px-1.5 py-0.5 text-[10px] text-amber-200/80 hover:border-red-500/50 hover:bg-red-500/15 hover:text-red-200 transition-colors"
        >
          ×
        </button>
      {/if}
    </div>
  {:else}
    {#if stitchJob}
      <div class="mb-2 flex items-center gap-2 rounded-lg border border-indigo-500/40 bg-indigo-500/10 px-2.5 py-1.5 text-[11px] text-indigo-100">
        <Spinner size="w-3 h-3" />
        <span class="min-w-0 flex-1 truncate tabular-nums">{stitchStatusText}</span>
        <button
          type="button"
          onclick={() => cancelActiveStitchPr()}
          class="shrink-0 rounded border border-indigo-400/30 px-2 py-0.5 text-[10px] text-indigo-200 hover:bg-indigo-500/20 hover:text-white transition-colors"
        >
          {locale.t("common.cancel")}
        </button>
      </div>
    {/if}
    {#if summary.count > 0}
      <div class="mb-2 space-y-1.5 rounded-lg border border-neutral-700 bg-neutral-800/70 px-2 py-1.5">
      <div class="flex items-center justify-between gap-2 text-[11px]">
        <button
          type="button"
          class="flex min-w-0 items-center gap-1.5 font-medium text-neutral-200 hover:text-white transition-colors"
          aria-label={headerTip}
          onclick={() => { clearHover(); onJumpToPreciseRef?.(); }}
          onmouseenter={(e) => { hoverAnchor = e.currentTarget; hoverIndex = -1; }}
          onmouseleave={clearHover}
          onfocusin={(e) => { hoverAnchor = e.currentTarget; hoverIndex = -1; }}
          onfocusout={clearHover}
        >
          <span class="h-1.5 w-1.5 shrink-0 rounded-full bg-amber-400" aria-hidden="true"></span>
          <span class="truncate">{locale.t("generation.novelai.reference.title")}</span>
          <span class="shrink-0 rounded bg-amber-500/15 px-1 py-px font-mono text-[10px] text-amber-300">
            {locale.t("characters.references.anlas_badge", { anlas: String(summary.anlas) })}
          </span>
        </button>
        {#if canCreateCharacterFromRefs || summary.count >= 2}
          <div class="flex items-center gap-2 shrink-0">
            {#if canCreateCharacterFromRefs}
              <button
                type="button"
                disabled={savedCharacters.creatingFromPreciseRefs}
                aria-label={locale.t("generation.novelai.reference.create_character_sheet")}
                onclick={() => { clearHover(); openCreateCharacterSheetModal(); }}
                class="inline-flex h-4 items-center gap-1 text-[10px] font-medium text-indigo-300 hover:text-indigo-200 disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
              >
                {#if savedCharacters.creatingFromPreciseRefs}
                  <Spinner size="w-2.5 h-2.5" />
                  <span>{locale.t("generation.novelai.reference.create_character_sheet_busy")}</span>
                {:else}
                  <span>{locale.t("generation.novelai.reference.create_character_sheet_short")}</span>
                {/if}
              </button>
            {/if}
            {#if summary.count >= 2}
              <button
                type="button"
                onclick={() => { clearHover(); generation.clearNovelAiDirectorReferences(); }}
                class="shrink-0 text-[10px] text-neutral-400 hover:text-red-300 transition-colors"
              >
                {locale.t("generation.novelai.reference.clear_all")}
              </button>
            {/if}
          </div>
        {/if}
      </div>
      <div class="flex flex-wrap gap-1">
        {#each summary.items as item (item.index)}
          {@const modeLabel = locale.t(novelAiReferenceLabelKey(item.baseType))}
          {@const targetLabel = item.characterName ?? modeLabel}
          {@const showSecondaryMode =
            Boolean(item.characterName) &&
            (item.baseType !== NAI_REF_CHARACTER ||
              (activeCountByCharId.get(item.characterId ?? "") ?? 0) > 1)}
          {@const itemTip = locale.t("generation.novelai.reference.active_strip_tip", {
            target: targetLabel,
            mode: modeLabel,
            anlas: String(PRECISE_REFERENCE_COST),
          })}
          {@const removeAria = locale.t("generation.novelai.reference.remove_aria", {
            target: targetLabel,
          })}
          <div class="inline-flex max-w-full items-center overflow-hidden rounded-full border border-amber-500/50 bg-neutral-950/60 text-[10px] text-amber-100">
            <button
              type="button"
              onclick={() => { clearHover(); onJumpToPreciseRef?.(); }}
              onmouseenter={(e) => { hoverAnchor = e.currentTarget; hoverIndex = item.index; }}
              onmouseleave={clearHover}
              onfocusin={(e) => { hoverAnchor = e.currentTarget; hoverIndex = item.index; }}
              onfocusout={clearHover}
              aria-label={itemTip}
              class="inline-flex min-w-0 items-center gap-1 py-0.5 pl-1 pr-1.5 hover:bg-amber-500/15 transition-colors"
            >
              <img src={novelAiBase64ToSrc(item.image)} alt="" class="h-4 w-4 shrink-0 rounded-sm object-cover" />
              <span class="max-w-28 truncate font-medium">{targetLabel}</span>
              {#if showSecondaryMode}
                <span class="shrink-0 text-[9px] text-amber-300/80">({modeLabel})</span>
              {/if}
            </button>
            <button
              type="button"
              onclick={() => { clearHover(); generation.removeNovelAiDirectorReference(item.index); }}
              title={locale.t("generation.novelai.reference.remove")}
              aria-label={removeAria}
              class="inline-flex h-5 items-center border-l border-amber-500/30 px-1.5 text-amber-300/80 hover:bg-red-500/20 hover:text-red-200 transition-colors"
            >
              ×
            </button>
          </div>
        {/each}
      </div>
    </div>
    {/if}
  {/if}
{/if}

<PreciseRefHoverTooltip
  anchor={hoverAnchor}
  items={hoveredItems}
  hint={hoverHint}
  onDismiss={clearHover}
/>
