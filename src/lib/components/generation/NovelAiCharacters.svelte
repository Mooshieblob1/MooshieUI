<script lang="ts">
  /**
   * Per-character prompts for NovelAI's V4+ structured prompt block.
   *
   * NovelAI splits a scene into a base prompt plus one block per character,
   * each with its own undesired content and an optional placement. Placement
   * is either left to NovelAI or set by hand; the hand-placed case opens the
   * position canvas in a modal (NovelAiPositionModal, mounted at the app root),
   * because at panel width the canvas was too small to place anything
   * precisely. Positions saved by the old inline canvas, and by the 5 by 5 grid
   * before it, load unchanged: all three write the same normalised 0..1 centre.
   */
  import { generation } from "../../stores/generation.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { enhanceChat } from "../../stores/enhanceChat.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { savedCharacters, type SavedCharacter } from "../../stores/savedCharacters.svelte.js";
  import {
    formatCharacterReferenceToast,
    syncCharacterReferencesAfterSceneApply,
  } from "../../utils/characterPreciseRef.js";
  import {
    describeActiveNovelAiDirectorReferences,
    matchCharacterCardsInText,
  } from "../../utils/characterPreciseRefLogic.js";
  import { PRECISE_REFERENCE_COST } from "../../utils/novelaiCost.js";
  import { novelAiBase64ToSrc } from "../../utils/novelaiImage.js";
  import { naiV5Variant, novelAiMaxCharacters } from "../../utils/novelaiModels.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import CharacterPickerModal from "./CharacterPickerModal.svelte";
  import NovelAiCharacterPrompt from "./NovelAiCharacterPrompt.svelte";
  import PreciseRefHoverTooltip from "./PreciseRefHoverTooltip.svelte";

  const characters = $derived(generation.novelaiSettings.characters);
  const maxCharacters = $derived(
    generation.effectiveNovelAiModel?.maxCharacters ?? novelAiMaxCharacters(generation.checkpoint),
  );
  const atLimit = $derived(characters.length >= maxCharacters);

  /** Nothing to place until at least one character is enabled. */
  const hasEnabledCharacter = $derived(characters.some((character) => character.enabled));

  /**
   * Isolate outfits needs two filled boxes, and opens the V5 Enhance review in the chat panel,
   * so it is offered on V5 models only.
   */
  const canIsolate = $derived(
    !!naiV5Variant(generation.checkpoint) &&
      characters.filter((character) => character.prompt.trim()).length >= 2,
  );
  const activePrSummary = $derived(
    describeActiveNovelAiDirectorReferences(
      generation.novelAiModel,
      generation.novelaiSettings.director_references,
      generation.isNovelAiInfill,
      savedCharacters.characters,
    ),
  );
  const activePrMetaByCharId = $derived.by(() => {
    const map = new Map<string, { count: number; anlas: number; image: string }>();
    for (const item of activePrSummary.items) {
      if (!item.characterId) continue;
      const existing = map.get(item.characterId);
      if (existing) {
        existing.count += 1;
        existing.anlas += PRECISE_REFERENCE_COST;
      } else {
        map.set(item.characterId, { count: 1, anlas: PRECISE_REFERENCE_COST, image: item.image });
      }
    }
    return map;
  });
  const cardById = $derived(
    new Map<string, SavedCharacter>(savedCharacters.characters.map((c) => [c.id, c])),
  );
  const activePrCards = $derived.by(() => {
    if (activePrSummary.characterIds.length === 0) return [];
    const activeIds = new Set(activePrSummary.characterIds);
    return savedCharacters.characters.filter((c) => activeIds.has(c.id));
  });
  const activeStitchedPr = $derived(
    activePrSummary.items.find((item) => item.stitchedTemporary) ?? null,
  );
  const enabledOrdinalByBox = $derived.by(() => {
    let nextOrdinal = 0;
    return characters.map((c) => {
      if (c.enabled && c.prompt.trim() !== "") {
        return nextOrdinal++;
      }
      return -1;
    });
  });
  const stitchedSlotByBox = $derived(
    characters.map((character, index) => {
      if (!activeStitchedPr || !character.enabled || !character.prompt.trim()) {
        return null;
      }
      const ids = activeStitchedPr.stitchedCharacterIds ?? [];
      const labels = activeStitchedPr.stitchedCharacterLabels ?? [];
      let slotIdx = character.source_character_id ? ids.indexOf(character.source_character_id) : -1;
      if (slotIdx === -1) {
        const ord = enabledOrdinalByBox[index] ?? -1;
        if (ord >= 0 && ord < labels.length) slotIdx = ord;
      }
      if (slotIdx === -1) return null;
      const bound = character.source_character_id ? cardById.get(character.source_character_id) : null;
      const label =
        labels[slotIdx]?.trim() ||
        bound?.name.trim() ||
        locale.t("generation.novelai.characters.label", { index: String(index + 1) });
      return { label, item: activeStitchedPr };
    }),
  );
  const matchedPrCardsByBox = $derived(
    characters.map((character) => {
      if (!character.enabled || !character.prompt.trim() || activePrCards.length === 0) {
        return [];
      }
      if (character.source_character_id && activePrMetaByCharId.has(character.source_character_id)) {
        const direct = cardById.get(character.source_character_id);
        if (direct) return [direct];
      }
      return matchCharacterCardsInText(activePrCards, [], {
        base: "",
        characters: [character.prompt],
      });
    }),
  );
  let hoveredBoxPrAnchor = $state<HTMLElement | null>(null);
  let hoveredBoxPrKey = $state<{ charId?: string; itemIndex?: number } | null>(null);
  const hoveredBoxPrItems = $derived.by(() => {
    if (!hoveredBoxPrKey) return [];
    if (hoveredBoxPrKey.itemIndex !== undefined) {
      return activePrSummary.items.filter((item) => item.index === hoveredBoxPrKey?.itemIndex);
    }
    if (hoveredBoxPrKey.charId) {
      return activePrSummary.items.filter((item) => item.characterId === hoveredBoxPrKey?.charId);
    }
    return [];
  });
  function clearBoxPrHover() {
    hoveredBoxPrAnchor = null;
    hoveredBoxPrKey = null;
  }

  let swapIndex = $state<number | null>(null);

  async function swapBoxCharacter(index: number, card: SavedCharacter) {
    swapIndex = null;
    const result = savedCharacters.insert(card, { mode: "replace", targetBoxIndex: index });
    if (result === "duplicate") {
      gallery.showToast(locale.t("characters.toast.already_in_prompt", { name: card.name }), "info");
      return;
    }
    gallery.showToast(
      locale.t("characters.toast.replaced_box", { name: card.name, n: String(index + 1) }),
      "success",
    );
    const refRes = await syncCharacterReferencesAfterSceneApply(
      card,
      savedCharacters.characters,
      savedCharacters.currentArchitecture,
      { pruneUnrelated: true },
    );
    const toast = formatCharacterReferenceToast(card.name, refRes);
    if (toast) gallery.showToast(locale.t(toast.key, toast.params), toast.type);
  }

  function findCardForSwap(box: (typeof characters)[number] | undefined): SavedCharacter | null {
    if (!box) return null;
    if (box.source_character_id) {
      const bound = cardById.get(box.source_character_id);
      if (bound) return bound;
    }
    if (!box.prompt.trim()) return null;
    return (
      matchCharacterCardsInText(savedCharacters.currentCharacters, [], {
        base: "",
        characters: [box.prompt],
      })[0] ?? null
    );
  }

  function isolateOutfits() {
    if (!enhanceChat.openIsolateReview()) {
      gallery.showToast(locale.t("prompt_assistant.nai_isolate_nothing"), "info");
    }
  }
</script>

<div class="space-y-3">
  <div class="flex items-center justify-between">
    <label class="text-xs text-neutral-400">
      {locale.t("generation.novelai.characters.title")}
      <InfoTip text={locale.t("generation.novelai.characters.tip")} />
    </label>
    <div class="flex items-center gap-1.5">
      {#if canIsolate}
        <button
          class="px-2 py-1 text-[11px] rounded-md bg-neutral-800 hover:bg-neutral-700 text-neutral-200"
          title={locale.t("prompt_assistant.nai_isolate_outfits_tip")}
          onclick={isolateOutfits}
        >
          {locale.t("prompt_assistant.nai_isolate_outfits")}
        </button>
      {/if}
      <button
        class="px-2 py-1 text-[11px] rounded-md bg-neutral-800 hover:bg-neutral-700 text-neutral-200 disabled:opacity-40 disabled:cursor-not-allowed"
        onclick={() => generation.addNovelAiCharacter()}
        disabled={atLimit}
      >
        {locale.t("generation.novelai.characters.add")}
      </button>
    </div>
  </div>

  {#if !generation.supportsNovelAiCharacters}
    <p class="text-[11px] text-amber-400/90">
      {locale.t("generation.novelai.characters.unsupported")}
    </p>
  {:else}
    {#if characters.length === 0}
      <p class="text-[11px] text-neutral-500">
        {locale.t("generation.novelai.characters.empty")}
      </p>
    {/if}

    {#each characters as character, index (index)}
      {@const matchedPrCards = matchedPrCardsByBox[index] ?? []}
      {@const stitchedSlot = stitchedSlotByBox[index] ?? null}
      {@const boundCard = character.source_character_id ? cardById.get(character.source_character_id) ?? null : null}
      <div class="rounded-lg border border-neutral-800 bg-neutral-900/60 p-3 space-y-2">
        <div class="flex items-center justify-between gap-2">
          <div class="flex min-w-0 flex-wrap items-center gap-1.5">
            <label class="flex items-center gap-2 text-xs text-neutral-300">
              <input
                type="checkbox"
                class="accent-indigo-500"
                checked={character.enabled}
                onchange={(e) =>
                  generation.updateNovelAiCharacter(index, {
                    enabled: e.currentTarget.checked,
                  })}
              />
              {locale.t("generation.novelai.characters.label", { index: String(index + 1) })}
            </label>
            {#if stitchedSlot}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <span
                class="inline-flex max-w-40 items-center gap-1 rounded-full border border-amber-500/50 bg-amber-500/15 px-1.5 py-px text-[10px] font-medium text-amber-200"
                onmouseenter={(e) => {
                  hoveredBoxPrAnchor = e.currentTarget;
                  hoveredBoxPrKey = { itemIndex: stitchedSlot.item.index };
                }}
                onmouseleave={clearBoxPrHover}
              >
                <img src={novelAiBase64ToSrc(stitchedSlot.item.image)} alt="" class="h-3.5 w-3.5 shrink-0 rounded-sm object-cover" />
                <span class="truncate">{locale.t("characters.references.pill_label")}: {stitchedSlot.label}</span>
              </span>
            {:else}
              {#each matchedPrCards as prCard (prCard.id)}
                {@const prMeta = activePrMetaByCharId.get(prCard.id)}
                {#if prMeta}
                  <!-- svelte-ignore a11y_no_static_element_interactions -->
                  <span
                    class="inline-flex max-w-40 items-center gap-1 rounded-full border border-amber-500/50 bg-amber-500/15 px-1.5 py-px text-[10px] font-medium text-amber-200"
                    onmouseenter={(e) => {
                      hoveredBoxPrAnchor = e.currentTarget;
                      hoveredBoxPrKey = { charId: prCard.id };
                    }}
                    onmouseleave={clearBoxPrHover}
                  >
                    <img src={novelAiBase64ToSrc(prMeta.image)} alt="" class="h-3.5 w-3.5 shrink-0 rounded-sm object-cover" />
                    <span class="truncate">{locale.t("characters.references.pill_label")}: {prCard.name}</span>
                  </span>
                {/if}
              {/each}
              {#if boundCard && !matchedPrCards.some((c) => c.id === boundCard.id)}
                <span class="max-w-36 truncate text-[11px] text-neutral-400">· {boundCard.name}</span>
              {/if}
            {/if}
          </div>
          <div class="flex items-center gap-1">
            {#if savedCharacters.currentCharacters.length > 0}
              <button
                type="button"
                class="px-2 py-0.5 text-[11px] rounded-md text-neutral-400 hover:text-indigo-300 hover:bg-neutral-800"
                title={locale.t("generation.novelai.characters.swap_tip")}
                onclick={() => (swapIndex = index)}
              >
                {locale.t("generation.novelai.characters.swap")}
              </button>
            {/if}
            <button
              class="px-2 py-0.5 text-[11px] rounded-md text-neutral-400 hover:text-red-400 hover:bg-neutral-800"
              title={locale.t("generation.novelai.characters.remove")}
              onclick={() => generation.removeNovelAiCharacter(index)}
            >
              {locale.t("generation.novelai.characters.remove")}
            </button>
          </div>
        </div>

        <NovelAiCharacterPrompt
          {index}
          field="prompt"
          value={character.prompt}
          placeholder={locale.t("generation.novelai.characters.prompt_placeholder")}
          minHeight="min-h-16"
        />

        <NovelAiCharacterPrompt
          {index}
          field="negative_prompt"
          value={character.negative_prompt}
          placeholder={locale.t("generation.novelai.characters.negative_placeholder")}
          minHeight="min-h-12"
        />
      </div>
    {/each}

    <div class="space-y-1.5">
      <span class="text-[11px] text-neutral-500">
        {locale.t("generation.novelai.characters.position")}<InfoTip text={locale.t("generation.novelai.characters.use_coords_desc")} />
      </span>
      <div class="flex items-center gap-2">
        <div class="flex gap-1 bg-neutral-900 rounded-lg p-1">
          <button
            class="px-2.5 py-0.5 text-[11px] rounded-md transition-colors {generation
              .novelaiSettings.use_coords
              ? 'text-neutral-400 hover:text-neutral-200'
              : 'bg-neutral-700 text-white'}"
            onclick={() => generation.updateNovelAiSettings({ use_coords: false })}
          >
            {locale.t("generation.novelai.characters.position_auto")}
          </button>
          <button
            class="px-2.5 py-0.5 text-[11px] rounded-md transition-colors {generation
              .novelaiSettings.use_coords
              ? 'bg-neutral-700 text-white'
              : 'text-neutral-400 hover:text-neutral-200'}"
            onclick={() => generation.updateNovelAiSettings({ use_coords: true })}
          >
            {locale.t("generation.novelai.characters.position_custom")}
          </button>
        </div>
        {#if generation.novelaiSettings.use_coords}
          <button
            class="px-2 py-1 text-[11px] rounded-md bg-neutral-800 hover:bg-neutral-700 text-neutral-200 disabled:opacity-40 disabled:cursor-not-allowed"
            onclick={() => (novelai.characterPositionOpen = true)}
            disabled={!hasEnabledCharacter}
          >
            {locale.t("generation.novelai.characters.edit_positions")}
          </button>
        {/if}
      </div>
    </div>

    {#if atLimit}
      <p class="text-[11px] text-neutral-500">
        {locale.t("generation.novelai.characters.limit", { count: String(maxCharacters) })}
      </p>
    {/if}
  {/if}
</div>

<PreciseRefHoverTooltip
  anchor={hoveredBoxPrAnchor}
  items={hoveredBoxPrItems}
  onDismiss={clearBoxPrHover}
/>

{#if swapIndex !== null}
  {@const currentCard = findCardForSwap(characters[swapIndex])}
  <CharacterPickerModal
    characters={savedCharacters.currentCharacters}
    selectedId={currentCard?.id ?? null}
    title={locale.t("generation.novelai.characters.swap_title", { n: String(swapIndex + 1) })}
    onselect={(card) => void swapBoxCharacter(swapIndex!, card)}
    onclose={() => { swapIndex = null; }}
  />
{/if}
