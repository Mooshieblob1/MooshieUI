<script lang="ts">
  /**
   * Configuration modal for "Create character + sheet" from active NovelAI
   * Precise References: lets the user name the card, switch between 3 or 4
   * turnaround views, toggle style chunks / artist styles / artist tags, and
   * attach or adjust optional Style Precise References for the sheet.
   */
  import { untrack } from "svelte";
  import { gallery, isVideoImage } from "../../stores/gallery.svelte.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { progress } from "../../stores/progress.svelte.js";
  import { promptPresets } from "../../stores/promptPresets.svelte.js";
  import { NOVELAI_ARCHITECTURE, savedCharacters } from "../../stores/savedCharacters.svelte.js";
  import { styles } from "../../stores/styles.svelte.js";
  import type { NovelAiDirectorReference, OutputImage } from "../../types/index.js";
  import {
    createCharacterWithSheetFromActivePreciseRefs,
    loadCreateCharacterSheetPrefs,
  } from "../../utils/characterFromPreciseRefs.js";
  import {
    buildCharacterDraftFromPreciseRefs,
    mergeSheetPreciseRefs,
    selectActivePreciseRefsForCharacterSheet,
    splitSheetPreciseRefs,
  } from "../../utils/characterFromPreciseRefsLogic.js";
  import {
    currentReferenceSize,
    loadPortraitExtras,
    type SheetTurnaroundViews,
  } from "../../utils/characterPortrait.js";
  import {
    blobsToNovelAiBase64s,
    characterReferenceBase64,
    outputImagesToBlobs,
    readImageBlobsFromClipboard,
    tauriDropFiles,
    tauriPathsToFiles,
  } from "../../utils/characterReferenceInput.js";
  import { currentImageToCharacterThumbnail } from "../../utils/characterThumbnail.js";
  import { estimateNovelAiCost } from "../../utils/novelaiCost.js";
  import { novelAiBase64ToSrc } from "../../utils/novelaiImage.js";
  import {
    NAI_REF_STYLE,
    NOVELAI_MAX_DIRECTOR_REFERENCES,
    NOVELAI_MEDIUM_EFFORT,
    naiV5Variant,
    novelAiEffortForcedByPreciseReference,
    novelAiReferenceLabelKey,
    novelAiUsesMediumEffort,
  } from "../../utils/novelaiModels.js";
  import { portal } from "../../utils/portal.js";
  import { CHECKERBOARD_CLASS } from "../../utils/transparentBackdrop.js";
  import GalleryPickerModal from "../gallery/GalleryPickerModal.svelte";
  import EditableValue from "../ui/EditableValue.svelte";
  import InfoTip from "../ui/InfoTip.svelte";
  import Spinner from "../ui/Spinner.svelte";

  interface Props {
    onclose: () => void;
  }

  let { onclose }: Props = $props();

  const initialSelected = untrack(() =>
    selectActivePreciseRefsForCharacterSheet(
      generation.novelAiModel,
      generation.novelaiSettings.director_references,
      generation.novelaiSettings.vibes.length,
    ),
  );
  const initialSplit = untrack(() => splitSheetPreciseRefs(initialSelected.refs));
  const initialDraft = untrack(() =>
    buildCharacterDraftFromPreciseRefs({
      activeRefs: initialSelected.refs,
      positivePrompt: generation.positivePrompt,
      negativePrompt: generation.negativePrompt,
      novelAiCharacters: generation.novelaiSettings.characters,
      savedCharacters: savedCharacters.characters,
      targetArchitecture: NOVELAI_ARCHITECTURE,
      formatDefaultName: (n) => locale.t("characters.extract_box_name", { n: String(n) }),
    }),
  );
  const rememberedExtras = untrack(() => loadPortraitExtras());
  const rememberedPrefs = untrack(() => loadCreateCharacterSheetPrefs());

  let name = $state(initialDraft.name);
  let sheetViews = $state<SheetTurnaroundViews>(rememberedPrefs.sheetViews);
  let artists = $state(rememberedExtras.artists);
  let chunkIds = $state<string[]>([...rememberedExtras.chunkIds]);
  let styleIds = $state<string[]>([...rememberedExtras.styleIds]);
  let stylePrs = $state<NovelAiDirectorReference[]>(
    initialSplit.styleRefs.map((r) => ({
      ...r,
      description: NAI_REF_STYLE,
      enabled: r.enabled !== false,
    })),
  );
  let styleBusy = $state(false);
  let styleDragOver = $state(false);
  let stylePickerOpen = $state(false);
  let styleFileInput = $state<HTMLInputElement | null>(null);
  let zoomedImage = $state<{ src: string; alt: string } | null>(null);
  let submitting = $state(false);

  const liveSelected = $derived(
    selectActivePreciseRefsForCharacterSheet(
      generation.novelAiModel,
      generation.novelaiSettings.director_references,
      generation.novelaiSettings.vibes.length,
    ),
  );
  const characterRefs = $derived(splitSheetPreciseRefs(liveSelected.refs).characterRefs);

  $effect(() => {
    if (!liveSelected.hasCharacterRef) {
      onclose();
    }
  });

  const novelAiModel = $derived(generation.novelAiModel);
  const showFidelity = $derived(novelAiModel?.preciseReferenceFidelity ?? false);
  const strengthMax = $derived(novelAiModel?.preciseReferenceStrengthMax ?? 1);
  const activeStylePrs = $derived(
    stylePrs.filter((r) => r.enabled !== false && r.image.length > 0),
  );
  const finalRefs = $derived(mergeSheetPreciseRefs(characterRefs, activeStylePrs));
  const remainingStyleSlots = $derived(
    Math.max(0, NOVELAI_MAX_DIRECTOR_REFERENCES - characterRefs.length - stylePrs.length),
  );
  const size = $derived(currentReferenceSize("sheet", sheetViews));

  const forcedHigh = $derived(
    novelAiEffortForcedByPreciseReference(novelAiModel, finalRefs, false),
  );

  const anlas = $derived.by(() => {
    if (!generation.isNovelAi) return null;
    const mediumEffort = novelAiUsesMediumEffort(
      novelAiModel,
      generation.novelaiSettings.effort,
      forcedHigh,
    );
    return estimateNovelAiCost({
      width: size.width,
      height: size.height,
      steps: mediumEffort ? NOVELAI_MEDIUM_EFFORT.steps : generation.steps,
      mediumEffort,
      nSamples: 1,
      strength: 1,
      isOpus: novelai.isOpus,
      opusExhausted: naiV5Variant(generation.checkpoint) !== null && novelai.opusAllowanceEmpty,
      vibeEncodes: 0,
      preciseReferences: finalRefs.length,
    });
  });

  const pickedUc = $derived([
    ...promptPresets.presets
      .filter((p) => chunkIds.includes(p.id) && p.negative.trim())
      .map((p) => ({ id: p.id, name: p.name, tags: p.negative.trim() })),
    ...styles.styles
      .filter((s) => styleIds.includes(s.id) && s.negative.trim())
      .map((s) => ({ id: s.id, name: s.name, tags: s.negative.trim() })),
  ]);

  const canSubmit = $derived(
    !submitting &&
      !savedCharacters.creatingFromPreciseRefs &&
      liveSelected.hasCharacterRef &&
      finalRefs.length > 0 &&
      generation.mode !== "video" &&
      Boolean(generation.checkpoint),
  );

  function toggleId(list: string[], id: string): string[] {
    return list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
  }

  function pushStyleImages(base64s: readonly string[]): {
    added: number;
    dupes: number;
    hitCap: boolean;
  } {
    let added = 0;
    let dupes = 0;
    let hitCap = false;
    const next = [...stylePrs];
    const maxStyles = Math.max(0, NOVELAI_MAX_DIRECTOR_REFERENCES - characterRefs.length);
    for (const img of base64s) {
      if (next.length >= maxStyles) {
        hitCap = true;
        break;
      }
      if (next.some((r) => r.image === img)) {
        dupes += 1;
        continue;
      }
      next.push({
        image: img,
        description: NAI_REF_STYLE,
        strength: 1.0,
        fidelity: 1.0,
        enabled: true,
      });
      added += 1;
    }
    if (added > 0) {
      stylePrs = next;
    }
    return { added, dupes, hitCap };
  }

  async function addStyleBlobs(blobs: readonly Blob[]) {
    if (blobs.length === 0 || styleBusy) return;
    styleBusy = true;
    try {
      const { images, failed } = await blobsToNovelAiBase64s(blobs);
      const res = pushStyleImages(images);
      if (res.hitCap) {
        gallery.showToast(
          locale.t("generation.novelai.reference.toast_full", {
            max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
          }),
          "info",
        );
      } else if (res.dupes > 0 && res.added === 0) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
      } else if (failed > 0 && res.added === 0 && res.dupes === 0) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
      }
    } finally {
      styleBusy = false;
    }
  }

  async function addStyleFromClipboard(clipboardItems?: DataTransferItemList) {
    const blobs = await readImageBlobsFromClipboard(clipboardItems);
    if (blobs.length === 0) {
      gallery.showToast(locale.t("common.no_clipboard_image"), "info");
      return;
    }
    await addStyleBlobs(blobs);
  }

  async function addStyleFromGallery(images: OutputImage[]) {
    stylePickerOpen = false;
    if (images.length === 0 || styleBusy) return;
    styleBusy = true;
    try {
      const blobs = await outputImagesToBlobs(images);
      styleBusy = false;
      if (blobs.length > 0) await addStyleBlobs(blobs);
      else gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
    } finally {
      styleBusy = false;
    }
  }

  async function addStyleFromCurrent() {
    const latest = gallery.sessionImages.find((image) => !isVideoImage(image)) ?? null;
    if (!progress.lastOutputImage && !latest) {
      gallery.showToast(locale.t("characters.thumbnail.no_current"), "info");
      return;
    }
    styleBusy = true;
    try {
      const imgs = await currentImageToCharacterThumbnail(progress.lastOutputImage, latest);
      if (!imgs) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
        return;
      }
      const base64 = await characterReferenceBase64(imgs);
      if (!base64) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
        return;
      }
      const res = pushStyleImages([base64]);
      if (res.hitCap) {
        gallery.showToast(
          locale.t("generation.novelai.reference.toast_full", {
            max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
          }),
          "info",
        );
      } else if (res.dupes > 0 && res.added === 0) {
        gallery.showToast(locale.t("generation.novelai.reference.toast_duplicate"), "info");
      }
    } finally {
      styleBusy = false;
    }
  }

  async function addStyleFromTauriPaths(paths: string[]) {
    try {
      const files = await tauriPathsToFiles(paths);
      await addStyleBlobs(files);
    } catch (err) {
      console.error("Sheet Style PR drop failed:", err);
      gallery.showToast(locale.t("generation.novelai.reference.toast_failed"), "error");
    }
  }

  async function submit() {
    if (!canSubmit) return;
    submitting = true;
    try {
      const created = await createCharacterWithSheetFromActivePreciseRefs({
        name,
        sheetViews,
        extras: { artists: artists.trim(), chunkIds, styleIds },
        styleReferences: activeStylePrs,
      });
      if (created) {
        onclose();
      }
    } finally {
      submitting = false;
    }
  }

  $effect(() => {
    const handler = (event: ClipboardEvent) => {
      if (stylePickerOpen || zoomedImage || remainingStyleSlots <= 0 || styleBusy) return;
      const el = event.target as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      void addStyleFromClipboard(event.clipboardData?.items);
    };
    window.addEventListener("paste", handler, { capture: true });
    return () => window.removeEventListener("paste", handler, { capture: true });
  });

  $effect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (zoomedImage) {
        e.preventDefault();
        e.stopImmediatePropagation();
        zoomedImage = null;
        return;
      }
      if (stylePickerOpen) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      onclose();
    };
    document.addEventListener("keydown", onKey, { capture: true });
    return () => document.removeEventListener("keydown", onKey, { capture: true });
  });

  const chipBase =
    "inline-flex items-center gap-1 px-2 py-0.5 text-[11px] rounded-full border transition-colors max-w-[12rem]";
  const chipOn = "border-neutral-400 bg-neutral-700 text-neutral-50";
  const chipOff =
    "border-neutral-700 text-neutral-400 hover:border-neutral-500 hover:text-neutral-200";
</script>

{#if stylePickerOpen}
  <GalleryPickerModal
    open={true}
    multiple
    max={Math.max(1, remainingStyleSlots)}
    title={locale.t("generation.novelai.reference.gallery_pick_title")}
    onselect={(images) => void addStyleFromGallery(images)}
    onclose={() => { stylePickerOpen = false; }}
  />
{:else if zoomedImage}
  <div
    use:portal
    class="fixed inset-0 z-230 flex items-center justify-center bg-black/80 backdrop-blur-sm p-4"
    role="dialog"
    aria-modal="true"
    aria-label={locale.t("generation.novelai.reference.zoom")}
    tabindex="-1"
  >
    <button
      type="button"
      class="absolute inset-0 h-full w-full cursor-default"
      aria-label={locale.t("common.close")}
      onclick={() => { zoomedImage = null; }}
    ></button>
    <div class="relative z-10 max-w-[90vw] max-h-[90vh]">
      <img
        src={zoomedImage.src}
        alt={zoomedImage.alt}
        class="max-w-[90vw] max-h-[85vh] rounded-lg border border-neutral-700 object-contain {CHECKERBOARD_CLASS}"
      />
      <button
        type="button"
        class="absolute top-2 right-2 w-7 h-7 flex items-center justify-center rounded-full bg-neutral-900/90 border border-neutral-700 text-neutral-300 hover:text-white"
        aria-label={locale.t("common.close")}
        onclick={() => { zoomedImage = null; }}
      >✕</button>
    </div>
  </div>
{:else}
  <div
    use:portal
    class="fixed inset-0 z-220 flex items-center justify-center bg-black/80 backdrop-blur-sm p-4"
    role="dialog"
    aria-modal="true"
    aria-label={locale.t("generation.novelai.reference.create_character_sheet")}
  >
    <button
      type="button"
      class="absolute inset-0 h-full w-full cursor-default"
      aria-label={locale.t("common.cancel")}
      onclick={onclose}
    ></button>

    <div class="relative z-10 flex max-h-[90vh] w-full max-w-lg flex-col gap-3 rounded-xl border border-neutral-700 bg-neutral-900 p-5 shadow-2xl">
      <div class="flex items-center justify-between gap-3">
        <h3 class="truncate text-sm font-semibold text-neutral-100">
          {locale.t("generation.novelai.reference.create_character_sheet")}
        </h3>
        <button
          type="button"
          class="text-neutral-500 hover:text-neutral-200 text-lg leading-none"
          onclick={onclose}
          aria-label={locale.t("common.cancel")}
        >✕</button>
      </div>

      <div class="min-h-0 flex-1 overflow-y-auto flex flex-col gap-3.5 pr-0.5">
        <div class="flex flex-col gap-1">
          <label for="create-sheet-char-name" class="text-xs font-medium text-neutral-300">
            {locale.t("generation.novelai.reference.create_sheet_name")}
          </label>
          <input
            id="create-sheet-char-name"
            type="text"
            bind:value={name}
            placeholder={initialDraft.name}
            spellcheck="false"
            class="w-full rounded border border-neutral-700 bg-neutral-800 px-2.5 py-1.5 text-xs text-neutral-100 placeholder-neutral-500 focus:outline-none focus:border-indigo-500"
          />
        </div>

        <div class="flex flex-col gap-1.5">
          <div class="flex items-center justify-between gap-2 text-xs font-medium text-neutral-300">
            <span>{locale.t("generation.novelai.reference.create_sheet_char_refs")}</span>
            <span class="text-[11px] font-normal tabular-nums text-neutral-500">
              {characterRefs.length}
            </span>
          </div>
          <div class="flex flex-wrap gap-2">
            {#each characterRefs as ref, i (i)}
              {@const src = novelAiBase64ToSrc(ref.image)}
              {@const modeLabel = locale.t(novelAiReferenceLabelKey(ref.description))}
              <button
                type="button"
                class="flex items-center gap-1.5 rounded-md border border-neutral-800 bg-neutral-950/60 p-1 pr-2 hover:border-indigo-500/70 transition-colors cursor-zoom-in"
                title={locale.t("generation.novelai.reference.zoom")}
                onclick={() => { zoomedImage = { src, alt: modeLabel }; }}
              >
                <img
                  {src}
                  alt={modeLabel}
                  width="36"
                  height="36"
                  class="w-9 h-9 rounded object-cover {CHECKERBOARD_CLASS}"
                />
                <span class="text-[11px] text-neutral-300">{modeLabel}</span>
              </button>
            {/each}
          </div>
        </div>

        <div class="border-t border-neutral-800/80 pt-3 flex items-center justify-between gap-3">
          <span class="inline-flex items-center gap-1.5 text-xs font-medium text-neutral-300">
            {locale.t("characters.reference_gen.sheet_views")}
            <InfoTip text={locale.t("characters.reference_gen.sheet_views_tip")} />
          </span>
          <div class="inline-flex items-center gap-1">
            {#each [[3, "characters.reference_gen.sheet_views_3"], [4, "characters.reference_gen.sheet_views_4"]] as const as [count, key] (count)}
              <button
                type="button"
                class="px-2.5 py-1 text-xs rounded border transition-colors {sheetViews === count
                  ? 'border-indigo-500 bg-indigo-500/20 text-indigo-200'
                  : 'border-neutral-700 text-neutral-400 hover:border-neutral-500 hover:text-neutral-200'}"
                aria-pressed={sheetViews === count}
                onclick={() => { sheetViews = count; }}
              >{locale.t(key)}</button>
            {/each}
          </div>
        </div>

        <div class="border-t border-neutral-800/80 pt-3 flex flex-col gap-2.5">
            {#if promptPresets.presets.length > 0}
              <div class="flex flex-col gap-1">
                <span class="text-xs font-medium text-neutral-300">
                  {locale.t("characters.portrait.chunks")}
                </span>
                <div class="flex flex-wrap gap-1">
                  {#each promptPresets.presets as preset (preset.id)}
                    <button
                      type="button"
                      class="{chipBase} {chunkIds.includes(preset.id) ? chipOn : chipOff}"
                      aria-pressed={chunkIds.includes(preset.id)}
                      title={preset.negative.trim()
                        ? `${preset.content}\n${locale.t("prompt_uc.pill_title", { tags: preset.negative.trim() })}`.trim()
                        : preset.content}
                      onclick={() => { chunkIds = toggleId(chunkIds, preset.id); }}
                    >
                      <span class="truncate">{preset.name}</span>
                      {#if preset.negative.trim()}
                        <span class="shrink-0 rounded-full border border-red-500/50 bg-red-500/10 px-1.5 py-px text-[9px] leading-none text-red-300">
                          {locale.t("prompt_uc.label")}
                        </span>
                      {/if}
                    </button>
                  {/each}
                </div>
              </div>
            {/if}

            {#if styles.styles.length > 0}
              <div class="flex flex-col gap-1">
                <span class="text-xs font-medium text-neutral-300">
                  {locale.t("characters.portrait.styles")}
                </span>
                <div class="flex flex-wrap gap-1">
                  {#each styles.styles as style (style.id)}
                    <button
                      type="button"
                      class="{chipBase} {styleIds.includes(style.id) ? chipOn : chipOff}"
                      aria-pressed={styleIds.includes(style.id)}
                      title={style.negative.trim()
                        ? `${style.artists.map((a) => a.tag).join(", ")}\n${locale.t("prompt_uc.pill_title", { tags: style.negative.trim() })}`.trim()
                        : style.artists.map((a) => a.tag).join(", ")}
                      onclick={() => { styleIds = toggleId(styleIds, style.id); }}
                    >
                      <span class="truncate">{style.name}</span>
                      {#if style.negative.trim()}
                        <span class="shrink-0 rounded-full border border-red-500/50 bg-red-500/10 px-1.5 py-px text-[9px] leading-none text-red-300">
                          {locale.t("prompt_uc.label")}
                        </span>
                      {/if}
                    </button>
                  {/each}
                </div>
              </div>
            {/if}

            <div class="flex flex-col gap-1">
              <label for="create-sheet-artists" class="inline-flex items-center gap-1.5 text-xs font-medium text-neutral-300">
                {locale.t("characters.portrait.artists")}
                <InfoTip text={locale.t("characters.portrait.artists_tip")} />
              </label>
              <input
                id="create-sheet-artists"
                type="text"
                bind:value={artists}
                spellcheck="false"
                class="w-full rounded border border-neutral-700 bg-neutral-800 px-2.5 py-1 text-[11px] text-neutral-100 focus:outline-none focus:border-indigo-500"
              />
            </div>

            {#if pickedUc.length > 0}
              <div class="flex flex-wrap items-center gap-1">
                {#each pickedUc as uc (uc.id)}
                  <span
                    class="max-w-[16rem] truncate rounded-full border border-red-500/50 bg-red-500/10 px-2 py-px text-[10px] text-red-300"
                    title={locale.t("prompt_uc.from_title", { name: uc.name, tags: uc.tags })}
                  >{uc.tags.replace(/\s*\n\s*/g, ", ")}</span>
                {/each}
              </div>
            {/if}
        </div>

        <div class="border-t border-neutral-800/80 pt-3 flex flex-col gap-2">
          <div class="flex items-center justify-between gap-2">
            <span class="inline-flex items-center gap-1.5 text-xs font-medium text-neutral-300">
              {locale.t("generation.novelai.reference.create_sheet_style_pr")}
              <InfoTip text={locale.t("generation.novelai.reference.create_sheet_style_pr_tip")} />
              {#if stylePrs.length > 0}
                <span class="text-[10px] font-normal tabular-nums text-neutral-500">
                  {activeStylePrs.length}/{stylePrs.length}
                </span>
              {/if}
            </span>
            {#if stylePrs.length > 0}
              <button
                type="button"
                class="text-[11px] text-neutral-500 hover:text-neutral-200"
                onclick={() => { stylePrs = []; }}
              >
                {locale.t("generation.novelai.reference.clear_all")}
              </button>
            {/if}
          </div>

          {#if remainingStyleSlots > 0}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
              use:tauriDropFiles={(paths) => void addStyleFromTauriPaths(paths)}
              class="border border-dashed rounded-lg px-2.5 py-2 text-center transition-colors {styleDragOver
                ? 'border-indigo-500 bg-indigo-500/10'
                : 'border-neutral-700 hover:border-neutral-600 bg-neutral-950/50'} {styleBusy
                ? 'opacity-40 pointer-events-none'
                : ''}"
              ondragenter={(e) => { e.preventDefault(); e.stopPropagation(); styleDragOver = true; }}
              ondragover={(e) => { e.preventDefault(); e.stopPropagation(); styleDragOver = true; }}
              ondragleave={() => { styleDragOver = false; }}
              ondrop={(e) => {
                e.preventDefault();
                e.stopPropagation();
                styleDragOver = false;
                const files = e.dataTransfer?.files;
                if (files && files.length > 0) void addStyleBlobs(Array.from(files));
              }}
            >
              <div class="flex items-center justify-center gap-2 flex-wrap text-[11px]">
                <span class="text-[10px] text-neutral-500">{locale.t("generation.image.drag_drop_or")}</span>
                <button
                  type="button"
                  class="text-emerald-400/80 hover:text-emerald-300"
                  onclick={() => void addStyleFromClipboard()}
                >{locale.t("generation.image.ctrl_v_paste")}</button>
                <span class="text-neutral-700">|</span>
                <button
                  type="button"
                  class="text-neutral-300 hover:text-white"
                  onclick={() => styleFileInput?.click()}
                >{locale.t("generation.image.select_image")}</button>
                <span class="text-neutral-700">|</span>
                <button
                  type="button"
                  class="text-indigo-400 hover:text-indigo-300"
                  onclick={() => { stylePickerOpen = true; }}
                >{locale.t("generation.novelai.reference.from_gallery")}</button>
                <span class="text-neutral-700">|</span>
                <button
                  type="button"
                  class="text-sky-400 hover:text-sky-300"
                  onclick={() => void addStyleFromCurrent()}
                >{locale.t("characters.thumbnail.current")}</button>
              </div>
            </div>
            <input
              bind:this={styleFileInput}
              type="file"
              accept="image/*"
              multiple
              class="hidden"
              onchange={(e) => {
                const files = e.currentTarget.files;
                if (files && files.length > 0) void addStyleBlobs(Array.from(files));
                e.currentTarget.value = "";
              }}
            />
          {/if}

          {#each stylePrs as reference, index (index)}
            {@const refEnabled = reference.enabled !== false}
            {@const src = novelAiBase64ToSrc(reference.image)}
            <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-2 flex gap-2.5 {!refEnabled ? 'opacity-50' : ''}">
              <button
                type="button"
                class="shrink-0 w-12 h-12 rounded overflow-hidden border border-neutral-800 hover:border-indigo-500/70 cursor-zoom-in {CHECKERBOARD_CLASS}"
                title={locale.t("generation.novelai.reference.zoom")}
                onclick={() => {
                  zoomedImage = {
                    src,
                    alt: locale.t("generation.novelai.reference.desc_style"),
                  };
                }}
              >
                <img
                  {src}
                  alt=""
                  width="48"
                  height="48"
                  class="w-full h-full object-cover"
                />
              </button>
              <div class="flex-1 min-w-0 space-y-1">
                <div class="flex items-center justify-between gap-2">
                  <label class="inline-flex items-center gap-1.5 text-[11px] text-neutral-300">
                    <input
                      type="checkbox"
                      class="accent-indigo-500 shrink-0"
                      checked={refEnabled}
                      aria-label={locale.t("generation.novelai.reference.enable")}
                      onchange={(e) => {
                        const checked = e.currentTarget.checked;
                        stylePrs = stylePrs.map((r, i) => (i === index ? { ...r, enabled: checked } : r));
                      }}
                    />
                    <span>{locale.t("generation.novelai.reference.desc_style")}</span>
                  </label>
                  <button
                    type="button"
                    class="px-1.5 py-0.5 text-[11px] rounded text-neutral-400 hover:text-red-400 hover:bg-neutral-800"
                    onclick={() => { stylePrs = stylePrs.filter((_, i) => i !== index); }}
                  >{locale.t("generation.novelai.reference.remove")}</button>
                </div>
                <div class="flex items-center gap-2 text-[10px] text-neutral-400">
                  <span class="shrink-0">{locale.t("generation.novelai.reference.strength")}</span>
                  <input
                    type="range"
                    min="0"
                    max={strengthMax}
                    step="0.05"
                    class="flex-1 accent-indigo-500"
                    value={Math.min(strengthMax, Math.max(0, reference.strength))}
                    oninput={(e) => {
                      const v = Number(e.currentTarget.value);
                      stylePrs = stylePrs.map((r, i) => (i === index ? { ...r, strength: v } : r));
                    }}
                  />
                  <span class="tabular-nums">
                    <EditableValue
                      value={reference.strength}
                      min={-5}
                      max={10}
                      step={0.05}
                      decimals={2}
                      onchange={(v) => {
                        stylePrs = stylePrs.map((r, i) => (i === index ? { ...r, strength: v } : r));
                      }}
                    />
                  </span>
                </div>
                {#if showFidelity}
                  <div class="flex items-center gap-2 text-[10px] text-neutral-400">
                    <span class="shrink-0">{locale.t("generation.novelai.reference.fidelity")}</span>
                    <input
                      type="range"
                      min="0"
                      max="1"
                      step="0.05"
                      class="flex-1 accent-indigo-500"
                      value={Math.min(1, Math.max(0, reference.fidelity))}
                      oninput={(e) => {
                        const v = Number(e.currentTarget.value);
                        stylePrs = stylePrs.map((r, i) => (i === index ? { ...r, fidelity: v } : r));
                      }}
                    />
                    <span class="tabular-nums">
                      <EditableValue
                        value={reference.fidelity}
                        min={-1}
                        max={1}
                        step={0.05}
                        decimals={2}
                        onchange={(v) => {
                          stylePrs = stylePrs.map((r, i) => (i === index ? { ...r, fidelity: v } : r));
                        }}
                      />
                    </span>
                  </div>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      </div>

      <div class="border-t border-neutral-800/80 pt-3 flex flex-wrap items-center justify-end gap-2">
        <span class="mr-auto text-[11px] tabular-nums text-neutral-500">
          {size.width} × {size.height}
        </span>
        <button
          type="button"
          class="px-3 py-1.5 text-xs rounded text-neutral-400 hover:text-neutral-200 hover:bg-neutral-800"
          onclick={onclose}
        >{locale.t("common.cancel")}</button>
        <button
          type="button"
          class="px-3 py-1.5 text-xs font-medium rounded bg-indigo-600 hover:bg-indigo-500 text-white disabled:opacity-40 disabled:cursor-not-allowed flex items-center gap-1.5"
          disabled={!canSubmit}
          onclick={() => void submit()}
        >
          {#if submitting || savedCharacters.creatingFromPreciseRefs}
            <Spinner size="w-3 h-3" />
          {/if}
          <span>{locale.t("generation.novelai.reference.create_sheet_submit")}</span>
          {#if anlas !== null}
            <span class="rounded bg-black/25 px-1.5 py-px text-[10px] font-normal tabular-nums">
              {anlas === 0
                ? locale.t("novelai.enhance.free")
                : locale.t("novelai.enhance.cost", { anlas: String(anlas) })}
            </span>
          {/if}
        </button>
      </div>
    </div>
  </div>
{/if}
