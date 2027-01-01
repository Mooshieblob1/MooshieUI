<script lang="ts">
  /**
   * Enhance as a chat with the prompt assistant, in a modal chat window.
   *
   * One window for every Enhance: NovelAI V5, every other image model, and
   * video (H3). Each keeps its own conversation (`enhanceChat.flow` follows the
   * model). The user asks for a prompt, gives feedback on one, or asks a
   * question; the assistant answers in the target model's format, with a reply
   * when it has something to say, and Apply writes the prompt for them. A V5
   * answer can also be opened in the per-field review (`NaiEnhanceReview`).
   *
   * Applying closes the window; Enhance opens it again on the same
   * conversation, so feedback on what was generated picks up where it left off.
   */
  import { tick } from "svelte";
  import { portal } from "../../utils/portal.js";
  import { currentEnhanceFlow, enhanceChat, NAI_MAX_REFERENCES, type ChatExchange } from "../../stores/enhanceChat.svelte.js";
  import { enhanceRecipes } from "../../stores/enhanceRecipes.svelte.js";
  import { enhancerSessions } from "../../stores/enhancerSessions.svelte.js";
  import { gallery } from "../../stores/gallery.svelte.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { promptAssistant } from "../../stores/promptAssistant.svelte.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import Spinner from "../ui/Spinner.svelte";
  import { architectureLabel, savedCharacters, type SavedCharacter } from "../../stores/savedCharacters.svelte.js";
  import { parseCharacterChatResponse } from "../../utils/characterChat.js";
  import {
    describeActiveNovelAiDirectorReferences,
    effectiveCharacterPreciseReferences,
    formatActivePreciseRefTargets,
  } from "../../utils/characterPreciseRefLogic.js";
  import { canGenericise, canSend, genericisePrompt, redoLast, sendMessage } from "../../utils/enhanceChatRunner.js";
  import { estimateStitchPrAnlas } from "../../utils/enhanceStitchPrLogic.js";
  import { parseNaiResponse } from "../../utils/naiParse.js";
  import { NAI_LANGUAGES } from "../../utils/naiLanguage.js";
  import type { NaiLanguageChoice } from "../../utils/naiLanguage.js";
  import type { NaiCanonPriority } from "../../utils/naiSavedCharacters.js";
  import {
    naiV5Variant,
    novelAiReferenceLabelKey,
  } from "../../utils/novelaiModels.js";
  import { PRECISE_REFERENCE_COST } from "../../utils/novelaiCost.js";
  import { fileToNovelAiBase64, novelAiBase64ToSrc } from "../../utils/novelaiImage.js";
  import { readClipboardImageSafe } from "../../utils/api.js";
  import { writeClipboardText } from "../../utils/clipboardText.js";
  import { loadOutputImageForGenerationInput } from "../../utils/galleryActions.js";
  import GalleryPickerModal from "../gallery/GalleryPickerModal.svelte";
  import CharacterPickerModal from "./CharacterPickerModal.svelte";
  import EnhanceRecipesPanel from "./EnhanceRecipesPanel.svelte";
  import NaiEnhanceReview from "./NaiEnhanceReview.svelte";
  import OpenRouterRecoveryActions from "./OpenRouterRecoveryActions.svelte";
  import PreciseRefHoverTooltip from "./PreciseRefHoverTooltip.svelte";
  import type { OutputImage } from "../../types/index.js";

  const OPTIONS_KEY = "mooshieui.enhanceChat.options";

  function readStored(key: string): string | null {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  }
  function writeStored(key: string, value: string) {
    try {
      localStorage.setItem(key, value);
    } catch {
      /* private mode: the default comes back next time */
    }
  }

  let optionsOpen = $state(readStored(OPTIONS_KEY) === "1");

  function toggleOptions() {
    optionsOpen = !optionsOpen;
    writeStored(OPTIONS_KEY, optionsOpen ? "1" : "0");
  }

  const flow = $derived(enhanceChat.flow);
  const isNai = $derived(flow === "nai");
  const isH3 = $derived(flow === "h3");
  const isGeneral = $derived(flow === "general");
  const isCharacter = $derived(flow === "character");
  const targetChar = $derived(
    isCharacter
      ? savedCharacters.characters.find((c) => c.id === enhanceChat.targetCharacterId) ?? null
      : null,
  );
  const characterChoices = $derived.by(() => {
    const list = [...savedCharacters.currentCharacters];
    if (targetChar && !list.some((c) => c.id === targetChar.id)) {
      list.unshift(targetChar);
    }
    return list;
  });
  const exchanges = $derived(enhanceChat.exchanges(flow));
  const sending = $derived(
    enhanceChat.sending?.flow === flow &&
      (flow === "character"
        ? !enhanceChat.sending?.characterId ||
          enhanceChat.sending.characterId === enhanceChat.targetCharacterId
        : enhanceChat.sending?.tabId === enhanceChat.activeTabId)
      ? enhanceChat.sending
      : null,
  );
  const error = $derived(enhanceChat.error?.flow === flow ? enhanceChat.error : null);
  const lastAt = $derived(exchanges[exchanges.length - 1]?.at);
  /**
   * A session holds up to 50 exchanges, each with a full prompt. Opening the
   * window renders only the newest few; the rest are one click away.
   */
  const SHOWN_STEP = 12;
  let shown = $state(SHOWN_STEP);
  const hidden = $derived(Math.max(0, exchanges.length - shown));
  const visible = $derived(hidden > 0 ? exchanges.slice(hidden) : exchanges);
  /** How many of the oldest exchanges the newest request had to leave out. */
  const dropped = $derived(enhanceChat.droppedCount(flow));
  const variant = $derived(naiV5Variant(generation.checkpoint));
  const title = $derived(
    isCharacter
      ? locale.t("characters.chat.title")
      : isH3
        ? locale.t("prompt_assistant.enhance_h3")
        : isNai
          ? locale.t("prompt_assistant.enhance_nai")
          : locale.t("prompt_assistant.enhance"),
  );
  // The saved characters V5 Enhance knows about, listed under the box so the
  // user knows which saved names will resolve to their cards.
  const savedNames = $derived(
    savedCharacters.currentCharacters
      .filter((c) => c.name.trim() && c.prompt.trim())
      .map((c) => c.name.trim()),
  );
  /** At least two filled boxes on a V5 model, which is when isolating means anything. */
  const canIsolateCurrent = $derived(
    !!variant && generation.novelaiSettings.characters.filter((c) => c.prompt.trim()).length >= 2,
  );
  const activeRefSummary = $derived(
    isNai || (isGeneral && generation.isNovelAi)
      ? describeActiveNovelAiDirectorReferences(
          generation.novelAiModel,
          generation.novelaiSettings.director_references,
          generation.isNovelAiInfill,
          savedCharacters.characters,
        )
      : { items: [], count: 0, anlas: 0, characterIds: [], characterNames: [] },
  );
  const activeRefTargets = $derived(
    formatActivePreciseRefTargets(activeRefSummary.items, (baseType) =>
      locale.t(novelAiReferenceLabelKey(baseType)),
    ),
  );
  const activeRefNotice = $derived(
    activeRefSummary.count > 0
      ? locale.t("generation.novelai.reference.enhance_active", {
          count: String(activeRefSummary.count),
          modes: activeRefTargets.detailed,
          anlas: String(activeRefSummary.anlas),
        })
      : "",
  );
  let headerPrAnchor = $state<HTMLElement | null>(null);
  const hasLivePrompt = $derived(enhanceChat.hasLivePrompt(flow));
  const sendable = $derived(!enhanceChat.busy && canSend(flow));
  const genericisable = $derived(!enhanceChat.busy && canGenericise(flow));

  function newChat() {
    enhanceChat.newChat(flow);
  }

  function isolateCurrent() {
    if (!enhanceChat.openIsolateReview()) {
      gallery.showToast(locale.t("prompt_assistant.nai_isolate_nothing"), "info");
    }
  }

  // ---- Scrolling --------------------------------------------------------

  let scroller = $state<HTMLDivElement | null>(null);
  let textarea = $state<HTMLTextAreaElement | null>(null);

  async function scrollToEnd() {
    await tick();
    scroller?.scrollTo({ top: scroller.scrollHeight });
  }

  // Each opening (or tab / character switch) starts from the newest few exchanges again.
  $effect(() => {
    if (enhanceChat.open) {
      void flow;
      void enhanceChat.activeTabId;
      void enhanceChat.targetCharacterId;
    }
    if (!enhanceChat.open || flow !== "character") {
      charPickerOpen = false;
    }
    shown = SHOWN_STEP;
    variantDraft = null;
  });

  // New messages, an answer on its way, a failure, another flow, another tab,
  // or the window opening: the newest message is the one to see.
  $effect(() => {
    void exchanges.length;
    void sending;
    void error;
    void flow;
    void enhanceChat.activeTabId;
    void enhanceChat.targetCharacterId;
    if (enhanceChat.open && enhanceChat.view === "chat") void scrollToEnd();
  });

  $effect(() => {
    if (enhanceChat.open && enhanceChat.view === "chat") void tick().then(() => textarea?.focus());
  });

  // ---- Attaching images ---------------------------------------------------

  let fileInput = $state<HTMLInputElement | null>(null);
  let pickerOpen = $state(false);
  let charPickerOpen = $state(false);
  /** Set while a picked image is being decoded, so the buttons cannot stack. */
  let attaching = $state(false);

  /**
   * Downscale and attach whatever the sources hand over, through the same
   * in-browser pass the NovelAI reference fields use: a 4 MB phone photo
   * becomes a ~1024px PNG before it ever reaches IPC.
   */
  async function attach(blobs: Blob[]) {
    if (blobs.length === 0 || attaching) return;
    attaching = true;
    try {
      const encoded: string[] = [];
      for (const blob of blobs.slice(0, enhanceChat.referenceSlotsLeft)) {
        const base64 = await fileToNovelAiBase64(blob);
        if (base64) encoded.push(base64);
      }
      if (encoded.length === 0) {
        gallery.showToast(locale.t("prompt_assistant.nai_reference_failed"), "error");
        return;
      }
      enhanceChat.addReferences(encoded);
    } catch (e) {
      console.error("Reference image attach failed:", e);
      gallery.showToast(locale.t("prompt_assistant.nai_reference_failed"), "error");
    } finally {
      attaching = false;
    }
  }

  async function attachFromClipboard() {
    try {
      const bytes = await readClipboardImageSafe();
      if (!bytes || bytes.length === 0) {
        gallery.showToast(locale.t("common.no_clipboard_image"), "error");
        return;
      }
      await attach([new Blob([new Uint8Array(bytes)], { type: "image/png" })]);
    } catch (e) {
      console.error("Reference image paste failed:", e);
      gallery.showToast(locale.t("common.no_clipboard_image"), "error");
    }
  }

  /** Gallery entries go through the same PNG decode the generation inputs use. */
  async function attachFromGallery(images: OutputImage[]) {
    try {
      const blobs: Blob[] = [];
      for (const image of images.slice(0, enhanceChat.referenceSlotsLeft)) {
        const { bytes } = await loadOutputImageForGenerationInput(image);
        blobs.push(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
      }
      await attach(blobs);
    } catch (e) {
      console.error("Reference image load from gallery failed:", e);
      gallery.showToast(locale.t("prompt_assistant.nai_reference_failed"), "error");
    }
  }

  /** An image pasted into the message box is attached, text pastes as usual. */
  function onPaste(e: ClipboardEvent) {
    const files = Array.from(e.clipboardData?.files ?? []).filter((f) => f.type.startsWith("image/"));
    if (files.length === 0) return;
    e.preventDefault();
    if (enhanceChat.canAddReference) void attach(files);
  }

  // ---- Keyboard -----------------------------------------------------------

  function onComposerKeydown(e: KeyboardEvent) {
    if (e.key !== "Enter" || e.isComposing) return;
    // Enter sends and Shift+Enter starts a new line. Ctrl+Enter sends too, and
    // claiming it here keeps the window-wide Ctrl+Enter from generating.
    if (e.shiftKey && !(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    void sendMessage();
  }

  function onPanelKeydown(e: KeyboardEvent) {
    // Inner picker overlays sit on top and close themselves on Escape.
    if (e.key === "Escape" && !pickerOpen && !charPickerOpen) {
      e.stopPropagation();
      if (enhanceChat.view === "memory") enhanceChat.finishMemoryReview(false);
      else if (enhanceChat.view === "review" || enhanceChat.view === "recipes") enhanceChat.backToChat();
      else enhanceChat.close();
    }
  }

  // ---- Answers --------------------------------------------------------------

  /** A V5 answer's fields, labelled for display. */
  function naiFields(prompt: string): { label: string; text: string; uc?: boolean }[] {
    const p = parseNaiResponse(prompt);
    const rows: { label: string; text: string; uc?: boolean }[] = [
      { label: locale.t("prompt_assistant.nai_field_base"), text: p.base },
    ];
    if (p.uc.trim()) rows.push({ label: locale.t("prompt_assistant.nai_field_uc"), text: p.uc, uc: true });
    p.characters.forEach((c, i) => {
      rows.push({ label: locale.t("prompt_assistant.nai_field_character", { index: String(i + 1) }), text: c });
      const uc = p.characterUcs[i];
      if (uc?.trim()) rows.push({ label: locale.t("prompt_assistant.nai_field_uc"), text: uc, uc: true });
    });
    return rows;
  }

  function applyNai(ex: ChatExchange) {
    if (!enhanceChat.applyAnswer(ex.at)) gallery.showToast(locale.t("prompt_assistant.chat_needs_v5"), "error");
  }

  function reviewNai(ex: ChatExchange) {
    if (!enhanceChat.reviewAnswer(ex.at)) gallery.showToast(locale.t("prompt_assistant.chat_needs_v5"), "error");
  }

  function saveRecipeFromAnswer(at: number) {
    const idx = exchanges.findIndex((item) => item.at === at);
    const slice = idx >= 0 ? exchanges.slice(Math.max(0, idx - 5), idx + 1) : exchanges.slice(-6);
    enhanceChat.openSaveRecipeFromChat(
      slice.map((item) => ({ user: item.user, reply: item.reply, prompt: item.prompt })),
    );
  }

  let variantDraft = $state<{ at: number; name: string } | null>(null);

  function openVariantPrompt(ex: ChatExchange, card: SavedCharacter | null) {
    if (!card) return;
    const parentId = card.parentId ?? card.id;
    const parentCard = savedCharacters.characters.find((c) => c.id === parentId) ?? card;
    const parsed = parseCharacterChatResponse(ex.prompt, card.name, card.negative);
    const label = parsed.proposal?.variant.trim() || locale.t("characters.dupes.variant_default");
    variantDraft = {
      at: ex.at,
      name: `${parentCard.name} (${label})`,
    };
  }

  function submitVariantDraft(targetId?: string) {
    if (!variantDraft) return;
    const { at, name } = variantDraft;
    if (enhanceChat.applyCharacterAsVariant(at, name, targetId)) {
      variantDraft = null;
    }
  }

  async function attachCardPicture() {
    const src = targetChar?.reference || targetChar?.thumbnail;
    if (!src || attaching || !enhanceChat.canAddReference) return;
    try {
      const resp = await fetch(src);
      if (!resp.ok) return;
      const blob = await resp.blob();
      await attach([blob]);
    } catch (e) {
      console.error("Card picture attach failed:", e);
      gallery.showToast(locale.t("prompt_assistant.nai_reference_failed"), "error");
    }
  }

  async function copy(text: string) {
    const ok = await writeClipboardText(text);
    gallery.showToast(locale.t(ok ? "common.copied" : "prompt_assistant.chat_copy_failed"), ok ? "success" : "error");
  }

  const btn =
    "rounded-lg border border-neutral-600 px-2 py-0.5 text-[10px] text-neutral-300 hover:bg-neutral-800 disabled:opacity-40";
  const iconBtn =
    "flex h-7 w-7 items-center justify-center rounded-lg text-neutral-400 hover:bg-neutral-800 hover:text-neutral-100 disabled:opacity-40";
</script>

{#snippet thumbs(refs: { id: string; base64: string; label: string }[])}
  <div class="flex flex-wrap justify-end gap-1">
    {#each refs as ref, i (ref.id)}
      <div class="relative">
        <img
          src={novelAiBase64ToSrc(ref.base64)}
          alt={locale.t("prompt_assistant.nai_reference_alt", { n: i + 1 })}
          title={ref.label || undefined}
          class="h-14 w-14 rounded-md border border-neutral-700 object-cover"
        />
        <span class="absolute left-0.5 top-0.5 rounded bg-black/70 px-1 text-[9px] tabular-nums text-neutral-200">{i + 1}</span>
      </div>
    {/each}
  </div>
{/snippet}

{#snippet answer(ex: ChatExchange)}
  {@const m = ex.meta}
  {@const isLast = ex.at === lastAt}
  <div class="flex flex-col items-start gap-1.5">
    {#if ex.reply}
      <div class="max-w-full whitespace-pre-wrap break-words rounded-2xl rounded-tl-sm bg-neutral-800 px-3 py-2 text-xs leading-relaxed text-neutral-100">
        {ex.reply}
      </div>
      {#if (m?.createdRecipeId && enhanceRecipes.getById(m.createdRecipeId)) || (m?.updatedRecipeId && enhanceRecipes.getById(m.updatedRecipeId))}
        {@const targetRecipeId = m?.createdRecipeId ?? m?.updatedRecipeId ?? ""}
        <div class="flex items-center gap-1.5">
          <button class={btn} onclick={() => enhanceChat.openEditRecipe(targetRecipeId)}>
            {locale.t("prompt_assistant.recipe_edit_created")}
          </button>
        </div>
      {/if}
    {/if}
    {#if ex.prompt}
      {@const charTargetId = m?.characterTargetId ?? enhanceChat.targetCharacterId ?? ""}
      {@const answerCard = isCharacter
        ? savedCharacters.characters.find((c) => c.id === charTargetId) ?? targetChar
        : null}
      {@const charProposal = isCharacter
        ? parseCharacterChatResponse(ex.prompt, answerCard?.name ?? "", answerCard?.negative ?? "").proposal
        : null}
      <div class="w-full rounded-xl border {m?.applied ? 'border-emerald-600/50' : 'border-neutral-700'} bg-neutral-950 p-2.5">
        {#if m?.notice}
          <div class="mb-2 rounded-lg border p-2 text-[11px] {m.notice.kind === 'warning' ? 'border-amber-500/40 bg-amber-500/10 text-amber-200' : 'border-indigo-500/40 bg-indigo-500/10 text-indigo-200'}">
            {m.notice.text}
          </div>
        {/if}
        {#if m?.note}
          <div class="mb-2 rounded-lg border border-amber-500/40 bg-amber-500/10 p-2 text-[11px] text-amber-200">{m.note}</div>
        {/if}
        {#if m?.problems && m.problems.length > 0}
          <div class="mb-2 rounded-lg border border-amber-500/40 bg-amber-500/10 p-2 text-[11px] text-amber-200">
            <div class="font-medium">{locale.t("prompt_assistant.nai_format_warning")}</div>
            <ul class="mt-1 list-disc space-y-0.5 pl-4">
              {#each m.problems as problem (problem)}
                <li>{problem}</li>
              {/each}
            </ul>
          </div>
        {/if}
        {#if m?.canon && m.canon.length > 0}
          <!-- A saved canon character whose card disagrees with canon. The
               answer went with one side; the other is one redo away. -->
          <div class="mb-2 rounded-lg border border-sky-500/40 bg-sky-500/10 p-2 text-[11px] text-sky-100">
            <div class="font-medium">{locale.t("prompt_assistant.nai_canon_title")}</div>
            <ul class="mt-1 list-disc space-y-0.5 pl-4">
              {#each m.canon as line, i (i)}
                <li>{line}</li>
              {/each}
            </ul>
            {#if isLast && m.request}
              <div class="mt-2 flex flex-wrap items-center gap-1.5">
                <span class="text-sky-200/80">{locale.t("prompt_assistant.nai_canon_question")}</span>
                {#each [["saved", "prompt_assistant.nai_canon_keep_saved"], ["canon", "prompt_assistant.nai_canon_use_canon"]] as [choice, key] (choice)}
                  <button
                    class="rounded-lg border px-2 py-0.5 text-[10px] disabled:cursor-default {enhanceChat.canonPriority === choice
                      ? 'border-sky-400 bg-sky-500/30 text-white'
                      : 'border-neutral-600 text-neutral-200 hover:bg-neutral-800'}"
                    aria-pressed={enhanceChat.canonPriority === choice}
                    disabled={enhanceChat.busy || enhanceChat.canonPriority === choice}
                    onclick={() => void redoLast("nai", ex.at, choice as NaiCanonPriority)}
                  >
                    {locale.t(key)}
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/if}

        {#if isCharacter && charProposal}
          <div class="max-h-80 space-y-1.5 overflow-y-auto">
            {#if charProposal.name && charProposal.name !== answerCard?.name}
              <div>
                <div class="text-[9px] uppercase tracking-wide text-neutral-500">{locale.t("characters.naming.name")}</div>
                <div class="text-[11px] font-medium text-neutral-100">{charProposal.name}</div>
              </div>
            {/if}
            <div>
              <div class="text-[9px] uppercase tracking-wide text-neutral-500">{locale.t("characters.review.prompt")}</div>
              <div class="whitespace-pre-wrap break-words text-[11px] text-neutral-200">{charProposal.prompt}</div>
            </div>
            {#if charProposal.negative}
              <div>
                <div class="text-[9px] uppercase tracking-wide text-red-400/80">{locale.t("characters.review.negative")}</div>
                <div class="whitespace-pre-wrap break-words text-[11px] text-neutral-400">{charProposal.negative}</div>
              </div>
            {/if}
          </div>
        {:else if isNai}
          <div class="max-h-80 space-y-1.5 overflow-y-auto">
            {#each naiFields(ex.prompt) as field, i (i)}
              <div>
                <div class="text-[9px] uppercase tracking-wide {field.uc ? 'text-red-400/80' : 'text-neutral-500'}">{field.label}</div>
                <div class="whitespace-pre-wrap break-words text-[11px] {field.uc ? 'text-neutral-400' : 'text-neutral-200'}">{field.text}</div>
              </div>
            {/each}
          </div>
        {:else}
          <div class="max-h-80 overflow-y-auto whitespace-pre-wrap break-words text-[11px] text-neutral-200">{ex.prompt}</div>
        {/if}

        {#if !isCharacter && (isNai || isGeneral) && generation.isNovelAi && generation.supportsNovelAiPreciseReference}
          {@const stitchPlan = isNai ? enhanceChat.answerStitchPlan(ex.at) : null}
          {@const stitchSlots = stitchPlan?.slots ?? []}
          {@const stitchSkippedCanon = Boolean(m?.stitchPr && stitchPlan?.allDirectCanon)}
          {@const stitchActive = Boolean(m?.stitchPr && !stitchPlan?.allDirectCanon && stitchSlots.length >= 2)}
          {#if stitchSlots.length >= 2}
            {@const stitchAnlas = stitchActive
              ? estimateStitchPrAnlas({
                  guideRefCounts: stitchSlots.map((s) => (s.guideEnabled ? s.guideRefCount : 0)),
                  reusedSlots: stitchSlots.map((s) => s.reusesImage),
                  skipAll: Boolean(stitchPlan?.cachedHit || stitchPlan?.allDirectCanon),
                  steps: generation.steps,
                  isOpus: novelai.isOpus,
                  opusExhausted: Boolean(variant) && novelai.opusAllowanceEmpty,
                })
              : 0}
            <div
              class="mt-2 flex flex-wrap items-center gap-1.5 rounded-lg border px-2 py-1 {stitchActive
                ? 'border-indigo-500/40 bg-indigo-500/10'
                : 'border-neutral-800 bg-neutral-900/50'}"
            >
              <span class="inline-flex items-center gap-1">
                <label class="inline-flex cursor-pointer items-center gap-1.5 text-[10px] font-medium {stitchActive ? 'text-indigo-200' : 'text-neutral-300'}">
                  <input
                    type="checkbox"
                    class="accent-indigo-500"
                    checked={Boolean(m?.stitchPr)}
                    onchange={() => enhanceChat.toggleAnswerStitchPr(ex.at)}
                  />
                  {locale.t("prompt_assistant.nai_stitch_pr")}
                </label>
                <InfoTip text={locale.t("prompt_assistant.nai_stitch_pr_tip")} />
              </span>
              {#if stitchSkippedCanon}
                <span class="inline-flex items-center gap-1 text-[10px] text-neutral-400">
                  <span>{locale.t("prompt_assistant.nai_stitch_pr_canon_skipped")}</span>
                  <InfoTip text={locale.t("prompt_assistant.nai_stitch_pr_canon_skipped_tip")} />
                </span>
              {:else if stitchActive}
                <div class="flex flex-wrap items-center gap-1 text-[10px]">
                  {#each stitchSlots as slot, idx (`${slot.boxIndex}:${slot.characterId ?? idx}`)}
                    {#if idx > 0}
                      <span class="text-neutral-500" aria-hidden="true">→</span>
                    {/if}
                    {#if slot.reusesImage && slot.stitchSource}
                      <span class="inline-flex items-center gap-1 px-1 py-0.5 text-neutral-200">
                        <span class="tabular-nums text-neutral-500">{idx + 1}.</span>
                        <img src={slot.stitchSource.thumbnail} alt="" class="h-3.5 w-3.5 rounded-sm object-cover" />
                        <span class="max-w-[7rem] truncate">{slot.label}</span>
                        <span class="text-[9px] text-emerald-300/80">
                          ({locale.t(
                            slot.stitchSource.kind === "saved_stitch"
                              ? "prompt_assistant.nai_stitch_pr_saved_ref"
                              : "prompt_assistant.nai_stitch_pr_frontal_ref",
                          )})
                        </span>
                      </span>
                    {:else if slot.isDirectCanon}
                      <span class="inline-flex items-center gap-1 px-1 py-0.5 text-neutral-300">
                        <span class="tabular-nums text-neutral-500">{idx + 1}.</span>
                        <span class="max-w-[7rem] truncate">{slot.label}</span>
                        <span class="text-[9px] text-neutral-500">({locale.t("prompt_assistant.nai_stitch_pr_canon")})</span>
                      </span>
                    {:else if slot.hasCardPr && slot.card}
                      {@const guideCard = slot.card}
                      <label
                        class="inline-flex cursor-pointer items-center gap-1 rounded border px-1.5 py-0.5 transition-colors {slot.guideEnabled
                          ? 'border-indigo-500/60 bg-indigo-500/20 text-indigo-100'
                          : 'border-neutral-700 bg-neutral-900/60 text-neutral-400'}"
                      >
                        <input
                          type="checkbox"
                          class="accent-indigo-500"
                          checked={slot.guideEnabled}
                          onchange={() => enhanceChat.toggleAnswerStitchGuide(ex.at, guideCard.id)}
                        />
                        <span class="tabular-nums opacity-75">{idx + 1}.</span>
                        {#if guideCard.thumbnail}
                          <img src={guideCard.thumbnail} alt="" class="h-3.5 w-3.5 rounded-sm object-cover" />
                        {/if}
                        <span class="max-w-[7rem] truncate">{slot.label}</span>
                      </label>
                    {:else}
                      <span class="inline-flex items-center gap-1 px-1 py-0.5 text-neutral-300">
                        <span class="tabular-nums text-neutral-500">{idx + 1}.</span>
                        <span class="max-w-[7rem] truncate">{slot.label}</span>
                        <span class="text-[9px] text-neutral-500">({locale.t("prompt_assistant.nai_stitch_pr_prompt_only")})</span>
                      </span>
                    {/if}
                  {/each}
                </div>
                <span class="ml-auto text-[10px] tabular-nums {stitchPlan?.cachedHit ? 'text-emerald-300/90' : 'text-neutral-400'}">
                  {stitchPlan?.cachedHit
                    ? locale.t("prompt_assistant.nai_stitch_pr_cached")
                    : locale.t("prompt_assistant.nai_stitch_pr_est", { anlas: String(stitchAnlas) })}
                </span>
              {/if}
            </div>
          {/if}
          {#if !stitchActive}
            {@const matchedCards = enhanceChat.matchedPreciseRefCards(ex.at)}
            {#if matchedCards.length > 0}
              {@const disabledSet = new Set(m?.disabledCharacterRefIds ?? [])}
              <div class="mt-2 flex flex-wrap items-center gap-1.5 rounded-lg border border-indigo-500/30 bg-indigo-500/10 px-2 py-1">
                <span class="text-[10px] font-medium text-indigo-200">
                  {locale.t("characters.references.enhance_attach_label")}
                </span>
                {#each matchedCards as card (card.id)}
                  {@const refCount = effectiveCharacterPreciseReferences(card).length}
                  {@const checked = !disabledSet.has(card.id)}
                  <label
                    class="inline-flex items-center gap-1 rounded border px-1.5 py-0.5 text-[10px] cursor-pointer transition-colors {checked
                      ? 'border-indigo-500/60 bg-indigo-500/20 text-indigo-100'
                      : 'border-neutral-700 bg-neutral-900/60 text-neutral-400'}"
                  >
                    <input
                      type="checkbox"
                      class="accent-indigo-500"
                      {checked}
                      onchange={() => enhanceChat.toggleAnswerCharacterRef(ex.at, card.id)}
                    />
                    {#if card.thumbnail}
                      <img src={card.thumbnail} alt="" class="w-3.5 h-3.5 rounded-sm object-cover" />
                    {/if}
                    <span class="truncate max-w-[8rem]">{card.name}</span>
                    <span class="tabular-nums opacity-80">
                      ({refCount}, +{refCount * PRECISE_REFERENCE_COST})
                    </span>
                  </label>
                {/each}
                {#if generation.novelaiSettings.vibes.length > 0}
                  <span
                    class="ml-auto rounded border border-amber-500/40 bg-amber-500/15 px-1.5 py-px text-[10px] text-amber-200"
                    title={locale.t("characters.references.toast_vibes_active")}
                  >
                    {locale.t("generation.novelai.vibe.title")}
                  </span>
                {/if}
              </div>
            {/if}
          {/if}
        {/if}

        <div class="mt-2 flex flex-wrap items-center gap-1.5">
          {#if isCharacter}
            <button
              class="rounded-lg bg-indigo-600 px-2.5 py-0.5 text-[11px] text-white hover:bg-indigo-500 disabled:opacity-40"
              disabled={!answerCard || !charProposal}
              onclick={() => enhanceChat.applyCharacterUpdate(ex.at, charTargetId)}
            >
              {locale.t("characters.chat.apply_update")}
            </button>
            <button
              class={btn}
              disabled={!answerCard || !charProposal}
              onclick={() => openVariantPrompt(ex, answerCard)}
            >
              {locale.t("characters.chat.save_variant")}
            </button>
          {:else if isNai}
            <button
              class="rounded-lg bg-indigo-600 px-2.5 py-0.5 text-[11px] text-white hover:bg-indigo-500 disabled:opacity-40"
              disabled={!variant}
              onclick={() => applyNai(ex)}
            >
              {locale.t("prompt_assistant.chat_apply")}
            </button>
            <button class={btn} disabled={!variant} onclick={() => reviewNai(ex)}>
              {locale.t("prompt_assistant.chat_review")}
            </button>
          {:else}
            <button
              class="rounded-lg bg-indigo-600 px-2.5 py-0.5 text-[11px] text-white hover:bg-indigo-500"
              onclick={() => enhanceChat.applyText(ex.at, ex.prompt, "replace")}
            >
              {locale.t("prompt_assistant.replace")}
            </button>
            <!-- H3 is one structured document; gluing a second one onto it
                 breaks the format, so it only replaces. -->
            {#if isGeneral && generation.positivePrompt?.trim()}
              <button class={btn} onclick={() => enhanceChat.applyText(ex.at, ex.prompt, "append")}>
                {locale.t("prompt_assistant.append")}
              </button>
            {/if}
          {/if}
          <button
            class={btn}
            title={locale.t("common.copy")}
            aria-label={locale.t("common.copy")}
            onclick={() => void copy(isCharacter && charProposal ? charProposal.prompt : ex.prompt)}
          >⧉</button>
          {#if !isH3 && !isCharacter}
            <button
              type="button"
              class={btn}
              disabled={enhanceChat.busy}
              title={locale.t("prompt_assistant.genericise_answer_tip")}
              onclick={() => void genericisePrompt(ex.prompt)}
            >
              {locale.t("prompt_assistant.genericise")}
            </button>
            <button
              class={btn}
              title={locale.t("prompt_assistant.recipe_save_from_chat_tip")}
              onclick={() => saveRecipeFromAnswer(ex.at)}
            >
              {locale.t("prompt_assistant.recipe_save_from_chat")}
            </button>
          {/if}
          {#if m?.characterApplied === "variant"}
            <span class="text-[10px] text-emerald-400">✓ {locale.t("characters.chat.variant_saved")}</span>
          {:else if m?.applied}
            <span class="text-[10px] text-emerald-400">✓ {locale.t("prompt_assistant.chat_applied")}</span>
          {/if}
        </div>
        {#if isCharacter && variantDraft && variantDraft.at === ex.at}
          <div class="mt-2 flex flex-wrap items-center gap-1.5 rounded-lg border border-neutral-800 bg-neutral-900/70 px-2 py-1.5">
            <input
              type="text"
              bind:value={variantDraft.name}
              maxlength={80}
              aria-label={locale.t("characters.dupes.variant_name")}
              placeholder={locale.t("characters.dupes.variant_name")}
              class="min-w-0 flex-1 rounded border border-neutral-700 bg-neutral-950 px-2 py-0.5 text-[11px] text-neutral-100 focus:border-indigo-500 focus:outline-none"
              onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); submitVariantDraft(charTargetId); } }}
            />
            <button
              type="button"
              class="rounded-lg bg-indigo-600 px-2 py-0.5 text-[10px] text-white hover:bg-indigo-500 disabled:opacity-40"
              disabled={!variantDraft.name.trim()}
              onclick={() => submitVariantDraft(charTargetId)}
            >
              {locale.t("characters.dupes.save")}
            </button>
            <button
              type="button"
              class={btn}
              onclick={() => { variantDraft = null; }}
            >
              {locale.t("common.cancel")}
            </button>
          </div>
        {/if}
        {#if m?.appliedRecipes && m.appliedRecipes.length > 0}
          <div class="mt-1.5 flex flex-wrap items-center gap-1">
            <span class="text-[10px] text-neutral-500">{locale.t("prompt_assistant.recipe_applied_label")}</span>
            {#each m.appliedRecipes as r (r.id)}
              <button
                type="button"
                class="rounded-full border border-indigo-500/40 bg-indigo-500/10 px-1.5 py-px text-[10px] text-indigo-300 hover:bg-indigo-500/20 disabled:opacity-50"
                disabled={!enhanceRecipes.getById(r.id)}
                title="#{r.slug}"
                onclick={() => enhanceChat.openEditRecipe(r.id)}
              >
                {r.name}
              </button>
            {/each}
          </div>
        {/if}
        {#if m?.pendingMemory && m.pendingMemory.length > 0}
          <div class="mt-2.5 space-y-1.5 border-t border-neutral-800 pt-2">
            <div class="text-[10px] font-medium text-neutral-300">{locale.t("characters.memory.review_title")}</div>
            {#each m.pendingMemory as item (item.key)}
              <div class="flex items-center gap-1.5 rounded border border-neutral-800 bg-neutral-900/70 px-2 py-1">
                <input type="checkbox" bind:checked={item.keep} class="shrink-0 accent-indigo-500" />
                <span class="shrink-0 rounded bg-sky-500/15 px-1.5 py-px text-[10px] text-sky-300">{item.ownerName}</span>
                <span class="shrink-0 font-mono text-[10px] text-neutral-400">{item.file}</span>
                <input
                  type="text"
                  bind:value={item.fact}
                  disabled={!item.keep}
                  aria-label={`${item.ownerName} ${item.file}`}
                  class="min-w-0 flex-1 rounded border border-neutral-700 bg-neutral-950 px-1.5 py-0.5 text-[11px] text-neutral-100 focus:border-indigo-500 focus:outline-none disabled:opacity-50"
                />
              </div>
            {/each}
            <div class="flex items-center justify-end gap-1.5">
              <button class={btn} onclick={() => enhanceChat.resolveInlineMemory(ex.at, false)}>
                {locale.t("characters.memory.discard")}
              </button>
              <button
                class="rounded-lg bg-indigo-600 px-2 py-0.5 text-[10px] text-white hover:bg-indigo-500 disabled:opacity-40"
                disabled={!m.pendingMemory.some((item) => item.keep && item.fact.trim())}
                onclick={() => enhanceChat.resolveInlineMemory(ex.at, true)}
              >
                {locale.t("characters.memory.keep")}
              </button>
            </div>
          </div>
        {/if}
      </div>
    {/if}
    {#if isLast && m?.request && !m?.createdRecipeId && !m?.updatedRecipeId}
      <button
        class="text-[10px] text-neutral-500 hover:text-neutral-200 disabled:opacity-40"
        disabled={enhanceChat.busy}
        onclick={() => void redoLast(flow, ex.at)}
      >
        ↻ {locale.t("prompt_assistant.chat_retry")}
      </button>
    {/if}
  </div>
{/snippet}

{#if enhanceChat.open}
  <div
    use:portal
    data-modal-open
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 sm:p-6"
    onclick={(e) => {
      // Closing keeps the conversation, so a click beside the chat may close it.
      // A review stays: picking fields is work a stray click should not undo.
      if (e.currentTarget === e.target && enhanceChat.view === "chat") enhanceChat.close();
    }}
    role="presentation"
  >
    <!-- The review is a two column diff of up to six fields, so it gets the
         width the old Enhance modal had; the chat reads better narrower. -->
    <div
      class="flex h-full w-full flex-col overflow-hidden border-neutral-700 bg-neutral-900 shadow-2xl sm:h-[85vh] sm:rounded-xl sm:border {enhanceChat.view === 'review'
        ? 'sm:max-w-[1400px]'
        : 'sm:max-w-3xl'}"
      role="dialog"
      aria-modal="true"
      aria-label={title}
      tabindex="-1"
      onkeydown={onPanelKeydown}
    >
      <header class="flex items-center gap-2 border-b border-neutral-800 px-3 py-2">
        {#if enhanceChat.view === "memory"}
          <h2 class="truncate text-sm font-semibold text-neutral-100">{locale.t("characters.memory.review_title")}</h2>
        {:else if enhanceChat.view === "review"}
          <button class={btn} onclick={() => enhanceChat.backToChat()}>← {locale.t("prompt_assistant.chat_back")}</button>
          <h2 class="truncate text-sm font-semibold text-neutral-100">{locale.t("prompt_assistant.nai_review_title")}</h2>
        {:else if enhanceChat.view === "recipes"}
          <button class={btn} onclick={() => enhanceChat.backToChat()}>← {locale.t("prompt_assistant.chat_back")}</button>
          <h2 class="truncate text-sm font-semibold text-neutral-100">{locale.t("prompt_assistant.recipe_title")}</h2>
        {:else}
          <h2 class="truncate text-sm font-semibold text-neutral-100">✨ {title}</h2>
          {#if isCharacter}
            {#if targetChar || characterChoices.length > 0}
              <button
                type="button"
                class="flex max-w-[14rem] items-center gap-1.5 rounded-lg border border-neutral-700 bg-neutral-950 px-2 py-0.5 text-xs text-neutral-100 hover:border-indigo-500/70 hover:bg-neutral-800/80 disabled:opacity-40"
                disabled={characterChoices.length === 0}
                title={locale.t("characters.review.target_character")}
                aria-label={locale.t("characters.review.target_character")}
                onclick={() => (charPickerOpen = true)}
              >
                {#if targetChar?.thumbnail}
                  <img src={targetChar.thumbnail} alt="" class="h-5 w-5 shrink-0 rounded border border-neutral-700 object-cover" />
                {:else}
                  <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5 shrink-0 text-neutral-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>
                {/if}
                <span class="truncate">{targetChar?.name ?? locale.t("characters.review.target_character")}</span>
                <svg xmlns="http://www.w3.org/2000/svg" class="h-3 w-3 shrink-0 text-neutral-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
              </button>
            {/if}
            {#if targetChar}
              <span class="shrink-0 rounded bg-neutral-800 px-1.5 py-0.5 text-[10px] text-neutral-400">
                {architectureLabel(targetChar.architecture)}
              </span>
            {/if}
          {:else}
            {#if isNai && variant}
              <span class="shrink-0 rounded bg-neutral-800 px-1.5 py-0.5 text-[10px] text-neutral-400">
                {locale.t(enhanceChat.curate || variant === "full" ? "prompt_assistant.nai_variant_full" : "prompt_assistant.nai_variant_curated")}
              </span>
            {/if}
            {#if activeRefSummary.count > 0}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <span
                class="max-w-52 shrink-0 truncate rounded border border-amber-500/45 bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-200"
                onmouseenter={(e) => { headerPrAnchor = e.currentTarget; }}
                onmouseleave={() => { headerPrAnchor = null; }}
              >
                {locale.t("generation.novelai.reference.enhance_badge", {
                  count: String(activeRefSummary.count),
                  targets: activeRefTargets.short,
                })}
              </span>
            {/if}
          {/if}
        {/if}
        <div class="ml-auto flex items-center gap-1">
          {#if enhanceChat.view === "chat" && isCharacter}
            <button
              class={btn}
              title={locale.t("characters.chat.back_enhance_tip")}
              onclick={() => enhanceChat.openChat(currentEnhanceFlow())}
            >
              ← {locale.t("characters.chat.back_enhance")}
            </button>
          {:else if enhanceChat.view === "chat" && !isH3}
            {#if savedCharacters.currentCharacters.length > 0}
              <button
                class={btn}
                title={locale.t("characters.chat.switch_tip")}
                onclick={() => enhanceChat.openCharacterChat()}
              >
                {locale.t("characters.chat.switch_button")}
              </button>
            {/if}
            <button
              class="rounded-lg border px-2 py-0.5 text-[10px] {enhanceRecipes.activeIds.length > 0
                ? 'border-indigo-500/70 bg-indigo-500/15 text-indigo-200 hover:bg-indigo-500/25'
                : 'border-neutral-600 text-neutral-300 hover:bg-neutral-800'}"
              title={locale.t("prompt_assistant.recipe_manage_tip")}
              onclick={() => enhanceChat.openRecipes()}
            >
              {locale.t("prompt_assistant.recipe_button")}{#if enhanceRecipes.activeIds.length > 0} ({enhanceRecipes.activeIds.length}){/if}
            </button>
          {/if}
          {#if enhanceChat.view === "chat" && exchanges.length > 0}
            <button class={btn} onclick={newChat}>⟲ {locale.t("prompt_assistant.chat_new")}</button>
          {/if}
          <button
            class={iconBtn}
            title={locale.t("common.close")}
            aria-label={locale.t("common.close")}
            onclick={() => (enhanceChat.view === "memory" ? enhanceChat.finishMemoryReview(false) : enhanceChat.close())}
          >✕</button>
        </div>
      </header>

      {#if enhanceChat.view === "memory" && enhanceChat.memoryReview}
        {@const rev = enhanceChat.memoryReview}
        <div class="flex min-h-0 flex-1 flex-col gap-3 p-4">
          <div class="min-h-0 flex-1 space-y-2 overflow-y-auto">
            {#each rev.items as item (item.key)}
              <div class="flex flex-col gap-1.5 rounded-lg border p-2.5 {item.keep ? 'border-neutral-700 bg-neutral-800/40' : 'border-neutral-800 opacity-60'}">
                <label class="flex items-center gap-2 text-xs text-neutral-200">
                  <input type="checkbox" bind:checked={item.keep} class="accent-indigo-500" />
                  <span class="rounded bg-sky-500/15 px-1.5 py-px text-[10px] text-sky-300">{item.ownerName}</span>
                  <span class="font-mono text-[11px] text-neutral-300">{item.file}</span>
                </label>
                <input
                  type="text"
                  bind:value={item.fact}
                  disabled={!item.keep}
                  aria-label={`${item.ownerName} ${item.file}`}
                  class="w-full rounded border border-neutral-700 bg-neutral-950 px-2 py-1.5 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none disabled:opacity-50"
                />
              </div>
            {/each}
          </div>
          <div class="flex items-center justify-end gap-2 border-t border-neutral-800 pt-3">
            <button
              class="rounded-lg px-3 py-1.5 text-xs text-neutral-400 hover:bg-neutral-800 hover:text-neutral-200"
              onclick={() => enhanceChat.finishMemoryReview(false)}
            >
              {locale.t("characters.memory.discard")}
            </button>
            <button
              class="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
              disabled={!rev.items.some((item) => item.keep && item.fact.trim())}
              onclick={() => enhanceChat.finishMemoryReview(true)}
            >
              {locale.t("characters.memory.keep")}
            </button>
          </div>
        </div>
      {:else if enhanceChat.view === "review"}
        <div class="min-h-0 flex-1 overflow-y-auto p-3">
          <NaiEnhanceReview />
        </div>
      {:else if enhanceChat.view === "recipes"}
        <EnhanceRecipesPanel />
      {:else}
        <div bind:this={scroller} class="min-h-0 flex-1 space-y-3 overflow-y-auto px-3 py-3">
          {#if isCharacter}
            {#if targetChar}
              <div class="rounded-lg border border-neutral-800 bg-neutral-950/60 p-2.5 text-[11px]">
                <div class="mb-1 flex items-center gap-2">
                  {#if targetChar.thumbnail}
                    <img src={targetChar.thumbnail} alt={targetChar.name} class="h-7 w-7 rounded border border-neutral-700 object-cover shrink-0" />
                  {/if}
                  <div class="min-w-0 flex-1">
                    <div class="text-[9px] uppercase tracking-wide text-neutral-500">{locale.t("characters.chat.current_card")}</div>
                    <div class="truncate text-xs font-medium text-neutral-100">{targetChar.name}</div>
                  </div>
                </div>
                <p class="max-h-24 overflow-y-auto whitespace-pre-wrap break-words font-mono text-[11px] text-neutral-300">
                  {targetChar.prompt || "—"}
                </p>
                {#if targetChar.negative}
                  <p class="mt-1 max-h-16 overflow-y-auto whitespace-pre-wrap break-words font-mono text-[10px] text-red-300/80">
                    <span class="font-semibold text-red-400/90">{locale.t("characters.negative_prefix")}</span> {targetChar.negative}
                  </p>
                {/if}
              </div>
            {:else}
              <p class="py-6 text-center text-xs text-neutral-500">{locale.t("characters.chat.no_characters")}</p>
            {/if}
          {/if}
          {#if hidden > 0}
            <button class="mx-auto block text-[10px] text-neutral-500 hover:text-neutral-200" onclick={() => (shown += SHOWN_STEP)}>
              {locale.t("prompt_assistant.chat_show_earlier", { count: hidden })}
            </button>
          {/if}
          {#each visible as ex, i (ex.at)}
            {#if dropped > 0 && i + hidden === dropped}
              <div class="flex items-center gap-2 text-[10px] text-neutral-500">
                <span class="h-px flex-1 bg-neutral-800"></span>
                {locale.t("prompt_assistant.session_trimmed")}
                <span class="h-px flex-1 bg-neutral-800"></span>
              </div>
            {/if}
            <div class="flex flex-col items-end gap-1">
              {#if ex.meta?.request?.references.length}
                {@render thumbs(ex.meta.request.references)}
              {/if}
              <div class="max-w-[85%] whitespace-pre-wrap break-words rounded-2xl rounded-tr-sm bg-indigo-600/80 px-3 py-2 text-xs text-white">{ex.user}</div>
            </div>
            {@render answer(ex)}
          {/each}

          {#if sending}
            <div class="flex flex-col items-end gap-1">
              {#if sending.references.length}
                {@render thumbs(sending.references)}
              {/if}
              {#if sending.text}
                <div class="max-w-[85%] whitespace-pre-wrap break-words rounded-2xl rounded-tr-sm bg-indigo-600/80 px-3 py-2 text-xs text-white">{sending.text}</div>
              {/if}
            </div>
            <div class="flex items-center gap-2 text-[11px] text-neutral-400">
              <Spinner size="w-3.5 h-3.5" />
              {promptAssistant.stage === "loading_model"
                ? locale.t("prompt_assistant.loading_model")
                : locale.t("prompt_assistant.chat_thinking")}
            </div>
          {/if}

          {#if error}
            <div class="rounded-lg border border-red-500/40 bg-red-500/10 p-2 text-[11px] text-red-200" role="alert">
              <div class="flex items-start gap-2">
                <span class="flex-1">{error.text}</span>
                <button class="text-red-300 hover:text-white" aria-label={locale.t("common.close")} onclick={() => enhanceChat.dismissError()}>✕</button>
              </div>
              {#if error.recovery}
                <OpenRouterRecoveryActions kind={error.recovery} onResolved={() => enhanceChat.dismissError()} />
              {/if}
            </div>
          {/if}
        </div>

        <div class="border-t border-neutral-800 p-2.5">
          {#if enhanceChat.references.length > 0}
            <div class="mb-2 flex flex-wrap gap-2">
              {#each enhanceChat.references as ref, i (ref.id)}
                <div class="w-20 shrink-0">
                  <div class="relative overflow-hidden rounded-lg border border-neutral-700 bg-neutral-900">
                    <img
                      src={novelAiBase64ToSrc(ref.base64)}
                      alt={locale.t("prompt_assistant.nai_reference_alt", { n: i + 1 })}
                      class="h-16 w-full object-cover"
                    />
                    <span class="absolute left-1 top-1 rounded bg-black/70 px-1 text-[10px] tabular-nums text-neutral-200">{i + 1}</span>
                    <button
                      class="absolute right-1 top-1 rounded bg-black/70 px-1 text-[10px] text-neutral-200 hover:bg-red-600/80"
                      title={locale.t("prompt_assistant.nai_reference_remove")}
                      aria-label={locale.t("prompt_assistant.nai_reference_remove")}
                      onclick={() => enhanceChat.removeReference(ref.id)}
                    >✕</button>
                  </div>
                  <input
                    type="text"
                    class="mt-1 w-full rounded border border-neutral-700 bg-neutral-950 px-1.5 py-0.5 text-[10px] text-neutral-200 placeholder:text-neutral-600 focus:border-indigo-500 focus:outline-none"
                    placeholder={locale.t("prompt_assistant.nai_reference_label_placeholder")}
                    aria-label={locale.t("prompt_assistant.nai_reference_label_placeholder")}
                    value={ref.label}
                    oninput={(e) => enhanceChat.setReferenceLabel(ref.id, (e.currentTarget as HTMLInputElement).value)}
                  />
                </div>
              {/each}
            </div>
          {/if}

          {#if !isH3 && !isCharacter && enhanceRecipes.recipes.length > 0}
            <div class="mb-2 flex flex-wrap items-center gap-1">
              {#each enhanceRecipes.recipes as recipe (recipe.id)}
                {@const active = enhanceRecipes.isActive(recipe.id)}
                <button
                  type="button"
                  class="rounded-full border px-2 py-0.5 text-[10px] transition-colors {active
                    ? 'border-indigo-500 bg-indigo-500/20 text-indigo-200 hover:bg-indigo-500/30'
                    : 'border-neutral-700 bg-neutral-900 text-neutral-400 hover:border-neutral-600 hover:text-neutral-200'}"
                  title="#{recipe.slug} - {recipe.intent}"
                  aria-pressed={active}
                  onclick={() => enhanceRecipes.toggleActive(recipe.id)}
                >
                  {recipe.name}
                </button>
              {/each}
              <button
                type="button"
                class="rounded-full border border-dashed border-neutral-700 px-2 py-0.5 text-[10px] text-neutral-500 hover:border-neutral-500 hover:text-neutral-200"
                title={locale.t("prompt_assistant.recipe_manage_tip")}
                aria-label={locale.t("prompt_assistant.recipe_title")}
                onclick={() => enhanceChat.openRecipes()}
              >+</button>
              {#if enhanceRecipes.activeIds.length >= 2}
                <button
                  type="button"
                  class="px-1.5 py-0.5 text-[10px] text-neutral-500 hover:text-neutral-200"
                  onclick={() => enhanceRecipes.clearActive()}
                >
                  {locale.t("prompt_assistant.recipe_clear_active")}
                </button>
              {/if}
            </div>
          {/if}

          <textarea
            bind:this={textarea}
            rows="3"
            class="max-h-48 min-h-[4.5rem] w-full resize-y rounded-lg border border-neutral-700 bg-neutral-950 p-2.5 text-xs text-neutral-100 placeholder:text-neutral-600 focus:border-indigo-500 focus:outline-none"
            placeholder={exchanges.length > 0
              ? locale.t("prompt_assistant.session_continue_placeholder")
              : isCharacter
                ? locale.t("characters.chat.placeholder")
                : isH3
                  ? locale.t("prompt_assistant.h3_input_placeholder")
                  : isGeneral
                    ? locale.t("prompt_assistant.general_input_placeholder")
                    : locale.t("prompt_assistant.nai_input_placeholder")}
            aria-label={title}
            bind:value={enhanceChat.input}
            onkeydown={onComposerKeydown}
            onpaste={onPaste}
          ></textarea>
          {#if isNai && savedNames.length > 0}
            <p class="mt-1 truncate text-[10px] text-neutral-500" title={savedNames.join(", ")}>
              {locale.t("prompt_assistant.nai_saved_characters", { names: savedNames.join(", ") })}
            </p>
          {/if}
          {#if !isCharacter && activeRefNotice}
            <p class="mt-1 text-[10px] text-amber-300/90">
              {activeRefNotice}
            </p>
          {/if}

          <div class="mt-1.5 flex flex-wrap items-center gap-1">
            <div class="flex items-center" title={locale.t("prompt_assistant.nai_references_hint", { max: NAI_MAX_REFERENCES })}>
              <button
                class={iconBtn}
                aria-label={locale.t("prompt_assistant.nai_reference_upload")}
                title={locale.t("prompt_assistant.nai_reference_upload")}
                disabled={attaching || !enhanceChat.canAddReference}
                onclick={() => fileInput?.click()}
              >
                <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21.44 11.05l-9.19 9.19a6 6 0 01-8.49-8.49l9.19-9.19a4 4 0 015.66 5.66l-9.2 9.19a2 2 0 01-2.83-2.83l8.49-8.48"/></svg>
              </button>
              <button
                class={iconBtn}
                aria-label={locale.t("prompt_assistant.nai_reference_paste")}
                title={locale.t("prompt_assistant.nai_reference_paste")}
                disabled={attaching || !enhanceChat.canAddReference}
                onclick={attachFromClipboard}
              >
                <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="8" y="2" width="8" height="4" rx="1"/><path d="M16 4h2a2 2 0 012 2v14a2 2 0 01-2 2H6a2 2 0 01-2-2V6a2 2 0 012-2h2"/></svg>
              </button>
              <button
                class={iconBtn}
                aria-label={locale.t("prompt_assistant.nai_reference_gallery")}
                title={locale.t("prompt_assistant.nai_reference_gallery")}
                disabled={attaching || !enhanceChat.canAddReference}
                onclick={() => (pickerOpen = true)}
              >
                <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="M21 15l-5-5L5 21"/></svg>
              </button>
              {#if isCharacter && (targetChar?.reference || targetChar?.thumbnail)}
                <button
                  class={iconBtn}
                  aria-label={locale.t("characters.chat.attach_card_picture")}
                  title={locale.t("characters.chat.attach_card_picture")}
                  disabled={attaching || !enhanceChat.canAddReference}
                  onclick={() => void attachCardPicture()}
                >
                  <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>
                </button>
              {/if}
              {#if enhanceChat.references.length > 0}
                <span class="px-1 text-[10px] tabular-nums text-neutral-500">{enhanceChat.references.length}/{NAI_MAX_REFERENCES}</span>
              {/if}
            </div>
            <input
              bind:this={fileInput}
              type="file"
              accept="image/*"
              multiple
              class="hidden"
              onchange={(e) => {
                const el = e.currentTarget as HTMLInputElement;
                void attach(el.files ? Array.from(el.files) : []);
                // Cleared so picking the same file twice in a row still fires.
                el.value = "";
              }}
            />
            {#if !isCharacter}
              <label
                class="ml-1 flex items-center gap-1.5 text-[10px] {hasLivePrompt
                  ? enhanceChat.includeExisting
                    ? 'cursor-pointer text-indigo-200'
                    : 'cursor-pointer text-neutral-300'
                  : 'cursor-not-allowed text-neutral-500 opacity-50'}"
                title={isNai
                  ? locale.t("prompt_assistant.nai_include_existing_tooltip")
                  : locale.t("prompt_assistant.general_include_existing_tooltip")}
              >
                <input
                  type="checkbox"
                  class="accent-indigo-500"
                  disabled={!hasLivePrompt}
                  checked={hasLivePrompt && enhanceChat.includeExisting}
                  onchange={(e) => {
                    enhanceChat.includeExisting = (e.currentTarget as HTMLInputElement).checked;
                  }}
                />
                {locale.t("prompt_assistant.nai_include_existing")}
              </label>
              {#if isNai && generation.supportsNovelAiPreciseReference}
                <span class="ml-1 inline-flex items-center gap-1">
                  <label
                    class="flex cursor-pointer items-center gap-1.5 text-[10px] {enhanceChat.stitchPr
                      ? 'text-indigo-200'
                      : 'text-neutral-300'}"
                  >
                    <input
                      type="checkbox"
                      class="accent-indigo-500"
                      checked={enhanceChat.stitchPr}
                      onchange={(e) => {
                        enhanceChat.stitchPr = (e.currentTarget as HTMLInputElement).checked;
                      }}
                    />
                    {locale.t("prompt_assistant.nai_stitch_pr")}
                  </label>
                  <InfoTip text={locale.t("prompt_assistant.nai_stitch_pr_tip")} />
                </span>
              {/if}
            {/if}
            <div class="ml-auto flex items-center gap-1">
              {#if isNai || isGeneral}
                <button
                  type="button"
                  class="rounded-lg border border-neutral-600 px-2.5 py-1 text-xs text-neutral-200 hover:bg-neutral-800 disabled:opacity-40"
                  disabled={!genericisable}
                  title={locale.t("prompt_assistant.genericise_tip")}
                  onclick={() => void genericisePrompt()}
                >
                  {locale.t("prompt_assistant.genericise")}
                </button>
              {/if}
              {#if !isCharacter || promptAssistant.canUseMemory}
                <button
                  class="{iconBtn} w-auto px-1.5 text-[10px] {optionsOpen ? 'text-neutral-100' : ''}"
                  aria-expanded={optionsOpen}
                  onclick={toggleOptions}
                >
                  ⚙ {locale.t("prompt_assistant.chat_options")}
                </button>
              {/if}
              {#if sending}
                <button
                  class="rounded-lg border border-neutral-600 px-3 py-1 text-xs text-neutral-200 hover:bg-neutral-800"
                  onclick={() => enhanceChat.stop()}
                >
                  ■ {locale.t("prompt_assistant.chat_stop")}
                </button>
              {:else}
                <button
                  class="rounded-lg bg-indigo-600 px-3 py-1 text-xs text-white hover:bg-indigo-500 disabled:opacity-40"
                  disabled={!sendable}
                  onclick={() => void sendMessage()}
                >
                  {locale.t("prompt_assistant.chat_send")}
                </button>
              {/if}
            </div>
          </div>

          {#if optionsOpen && (!isCharacter || promptAssistant.canUseMemory)}
            <div class="mt-2 flex flex-wrap items-center gap-2 border-t border-neutral-800 pt-2">
              {#if !isCharacter}
                <button class={btn} disabled={!generation.positivePrompt?.trim()} onclick={() => enhanceChat.copyExistingPrompt()}>
                  {locale.t("prompt_assistant.nai_copy_existing")}
                </button>
              {/if}
              {#if isNai && canIsolateCurrent}
                <button class={btn} title={locale.t("prompt_assistant.nai_isolate_outfits_tip")} onclick={isolateCurrent}>
                  {locale.t("prompt_assistant.nai_isolate_outfits")}
                </button>
              {/if}
              {#if isGeneral}
                <div class="flex items-center gap-1 text-[10px] text-neutral-400">
                  <span>{locale.t("prompt_assistant.length")}:</span>
                  {#each ["short", "medium", "detailed"] as const as len (len)}
                    <button
                      class="rounded border px-1.5 py-0.5 {enhanceChat.length === len
                        ? 'border-[var(--theme-accent-500)] text-neutral-100'
                        : 'border-neutral-600 text-neutral-400 hover:bg-neutral-800'}"
                      onclick={() => (enhanceChat.length = len)}
                    >
                      {locale.t(`prompt_assistant.length_${len}`)}
                    </button>
                  {/each}
                </div>
                <label class="flex cursor-pointer items-center gap-1.5 text-[10px] text-neutral-300">
                  <input type="checkbox" class="accent-indigo-500" bind:checked={enhanceChat.includeArtists} />
                  {locale.t("prompt_assistant.include_artists")}
                </label>
              {:else if isNai}
                <!-- V5 writes the scene body in the prompt's own language. Detection
                     is unreliable on a short Latin prompt, so the guess is overridable. -->
                <select
                  class="rounded-lg border border-neutral-600 bg-neutral-900 px-1.5 py-0.5 text-[10px] text-neutral-300 focus:border-indigo-500 focus:outline-none"
                  title={locale.t("prompt_assistant.nai_language_tooltip")}
                  aria-label={locale.t("prompt_assistant.nai_language")}
                  value={generation.naiEnhanceLanguage}
                  onchange={(e) => {
                    generation.naiEnhanceLanguage = (e.currentTarget as HTMLSelectElement).value as NaiLanguageChoice;
                    generation.saveSettings();
                  }}
                >
                  <option value="auto">{locale.t("prompt_assistant.nai_language_auto")}</option>
                  {#each NAI_LANGUAGES as lang (lang.code)}
                    <option value={lang.code}>{lang.label}{lang.official ? "" : " *"}</option>
                  {/each}
                </select>
                <label class="flex cursor-pointer items-center gap-1.5 text-[10px] text-neutral-300" title={locale.t("prompt_assistant.nai_curate_tooltip")}>
                  <input type="checkbox" class="accent-indigo-500" bind:checked={enhanceChat.curate} />
                  {locale.t("prompt_assistant.nai_curate")}
                </label>
                <label class="flex cursor-pointer items-center gap-1.5 text-[10px] text-neutral-300" title={locale.t("prompt_assistant.nai_keep_artists_tooltip")}>
                  <input
                    type="checkbox"
                    class="accent-indigo-500"
                    checked={generation.naiEnhanceKeepArtists}
                    onchange={(e) => {
                      generation.naiEnhanceKeepArtists = (e.currentTarget as HTMLInputElement).checked;
                      generation.saveSettings();
                    }}
                  />
                  {locale.t("prompt_assistant.nai_keep_artists")}
                </label>
              {/if}
              <!-- General Enhance sends memory notes too, so it gets the same switch. -->
              {#if !isH3 && promptAssistant.canUseMemory}
                <label class="flex cursor-pointer items-center gap-1.5 text-[10px] text-neutral-300" title={locale.t("prompt_assistant.nai_use_memory_tooltip")}>
                  <input type="checkbox" class="accent-indigo-500" bind:checked={enhanceChat.useMemory} />
                  {locale.t("prompt_assistant.nai_use_memory")}
                </label>
              {/if}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/if}

<!-- Outside the window so its own overlay stacks on top of it, and mounted
     only while picking so the gallery is not read behind a closed chat. -->
{#if pickerOpen}
  <GalleryPickerModal
    open={pickerOpen}
    multiple
    max={enhanceChat.referenceSlotsLeft}
    title={locale.t("prompt_assistant.nai_reference_pick_title")}
    onselect={(images) => void attachFromGallery(images)}
    onclose={() => (pickerOpen = false)}
  />
{/if}

{#if charPickerOpen && isCharacter}
  <CharacterPickerModal
    characters={characterChoices}
    selectedId={enhanceChat.targetCharacterId}
    onselect={(card) => {
      enhanceChat.selectTargetCharacter(card.id);
      charPickerOpen = false;
    }}
    onclose={() => (charPickerOpen = false)}
  />
{/if}

<PreciseRefHoverTooltip
  anchor={headerPrAnchor}
  items={activeRefSummary.items}
  onDismiss={() => { headerPrAnchor = null; }}
/>
