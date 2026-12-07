<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { on } from "svelte/events";
  import { autocomplete, type TagEntry } from "../../stores/autocomplete.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { shortcuts } from "../../stores/shortcuts.svelte.js";
  import { generation } from "../../stores/generation.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { modelCategories } from "../../stores/modelCategories.svelte.js";
  import { promptPresets } from "../../stores/promptPresets.svelte.js";
  import { loraKeywords, normalizeKeyword } from "../../stores/loraKeywords.svelte.js";
  import { loraTriggers } from "../../stores/loraTriggers.svelte.js";
  import { h3UserLoraChoices } from "../../utils/h3Models.js";
  import {
    categoryContrastText,
    filterLoraAutocomplete,
    findLoraAutocompleteContext,
    formatLoraInsertion,
    type LoraAutocompleteContext,
    type LoraAutocompleteMatch,
  } from "../../utils/modelCategorySearch.js";
  import { triggerParts } from "../../utils/loraTriggerText.js";
  import {
    renderHighlightedPrompt,
    hasSchedulingTags,
    hasPresetTokens,
    hasLoraWordInPrompt,
    findPromptInertRangeContaining,
  } from "../../utils/promptSchedule.js";
  import {
    getPromptClickableSegments,
    type PromptClickableSegment,
  } from "../../utils/promptClickableRanges.js";
  import { adjustWeightText, isNonNumericWeightSelection } from "../../utils/promptWeightAdjust.js";
  import {
    getUnknownTagRanges,
    buildSpellcheckPieces,
    type SpellcheckDialect,
    type SpellcheckPiece,
  } from "../../utils/promptSpellcheck.js";
  import {
    SYNTAX_ANGLE_LOOKBEHIND,
    escapeEmphasisMarks,
  } from "../../utils/promptSyntaxEscape.js";
  import { CLIP_CHUNK_SIZE, estimatePromptTokens, promptTokenLimit } from "../../utils/promptTokens.js";
  import { findCommentRanges, stripPromptComments, toggleLineComments } from "../../utils/promptComments.js";
  import { findMatches, replaceAllMatches } from "../../utils/promptFind.js";
  import { insertTagAfter, normalizePromptTag, promptTagSet } from "../../utils/relatedTags.js";
  import { findTagCore } from "../../utils/promptTagAffixes.js";
  import { relatedTags, type RelatedTag, type RelatedTags } from "../../utils/api.js";
  import ContextMenu, { type ContextMenuItem } from "../ui/ContextMenu.svelte";
  import { readClipboardText, writeClipboardText } from "../../utils/clipboardText.js";

  interface Props {
    value: string;
    id?: string;
    ariaLabel?: string;
    placeholder?: string;
    rows?: number;
    minHeight?: string;
    storageKey?: string;
    compact?: boolean;
    /**
     * Danbooru tag assistance: the completion dropdown, the unknown-tag
     * spellcheck underline, and the clickable-tag overlay. One flag rather than
     * three, because all three read the same tag index and are wrong in exactly
     * the same places — a prose prompt (H3 video) is not made of tags, so
     * completing, underlining and linking them all misfire together.
     */
    tagAssist?: boolean;
    /**
     * Highlight prompt words inserted via a LoRA's trigger-word chip
     * (tracked per-LoRA in `generation.loras[].insertedWords`). Only the
     * positive-prompt instance should set this — trigger words are only
     * ever inserted into `generation.positivePrompt`, so lighting up the
     * same literal text in the negative prompt or region boxes would be
     * a false positive.
     */
    highlightLoraWords?: boolean;
    /**
     * Put keywords of the enabled LoRAs at the top of the completion dropdown
     * (Settings > Autocomplete can turn this off everywhere). The negative
     * prompt passes false: trigger words don't belong there.
     */
    suggestLoraKeywords?: boolean;
  }

  /** A dropdown row: a tag from the taglist, or an enabled LoRA's keyword. */
  type Suggestion = TagEntry & {
    /** Set for LoRA keyword rows: the LoRA filename it came from. */
    loraFile?: string;
    /** Display name of that LoRA, for the row tooltip. */
    loraLabel?: string;
  };

  let {
    value = $bindable(),
    id,
    ariaLabel,
    placeholder = "",
    rows = 4,
    minHeight = "min-h-25",
    storageKey,
    compact = false,
    tagAssist = true,
    highlightLoraWords = false,
    suggestLoraKeywords = true,
  }: Props = $props();

  const textBoxTypography = $derived(compact ? "px-2 py-1 text-xs leading-4" : "px-3 py-2 text-sm leading-5");
  const toolbarButtonClass = $derived(
    compact
      ? "shrink-0 rounded border border-neutral-700 bg-neutral-900 px-1.5 py-0.5 text-[10px] text-neutral-300 enabled:hover:border-indigo-500 enabled:hover:text-indigo-200 transition-colors disabled:opacity-40 disabled:cursor-not-allowed"
      : "shrink-0 rounded border border-neutral-700 bg-neutral-900 px-2 py-0.5 text-[10px] text-neutral-300 enabled:hover:border-indigo-500 enabled:hover:text-indigo-200 transition-colors disabled:opacity-40 disabled:cursor-not-allowed",
  );

  // Restored height is applied as inline style (set in $effect on mount).
  let resizeStyle = $state("");

  /**
   * Format a tag name for insertion into the prompt. Escapes parentheses for
   * models that take raw tags, plus any trailing +/- run so a name like
   * `blood+` or `9-nine-` survives instead of being read as InvokeAI emphasis
   * at send time. Both escapes are stripped again when the prompt is sent.
   */
  function formatTagForPrompt(name: string): string {
    // Emphasis escaping runs last, on the paren-escaped text, because that is
    // what the translator sees: in `moon knight \(disney+\)` the `+` is already
    // shielded by the trailing `\)`, and escaping it there would leave a stray
    // backslash in the prompt.
    return escapeEmphasisMarks(
      name.replace(/_/g, " ").replace(/\(/g, "\\(").replace(/\)/g, "\\)"),
    );
  }

  /** Format a tag name for display in the dropdown (always clean, no escapes). */
  function formatTagForDisplay(name: string): string {
    return name.replace(/_/g, " ");
  }

  let textareaEl = $state<HTMLTextAreaElement | null>(null);
  let backdropEl = $state<HTMLDivElement | null>(null);
  let clickMirrorEl = $state<HTMLDivElement | null>(null);
  let spellcheckOverlayEl = $state<HTMLDivElement | null>(null);
  let spellMenuVisible = $state(false);
  let spellMenuX = $state(0);
  let spellMenuY = $state(0);
  let spellMenuItems = $state<ContextMenuItem[]>([]);
  let scrollbarWidth = $state(0);
  let overlayScrollTop = $state(0);
  let overlayScrollLeft = $state(0);

  /**
   * The overlays mirror the textarea character for character, so their content box has
   * to match its content box exactly: a sub-pixel difference moves wrap points and the
   * mirror gains or loses a line. The textarea reserves a scrollbar gutter, so the
   * overlays must reserve an identical one. `scrollbar-gutter: stable` lets the engine
   * do that at full precision (it applies to `overflow: hidden` boxes too). The JS
   * fallback can only ever be an integer approximation, because offsetWidth and
   * clientWidth are rounded — measurably wrong at 125%/150% display scaling.
   */
  const supportsScrollbarGutter =
    typeof CSS !== "undefined" &&
    typeof CSS.supports === "function" &&
    CSS.supports("scrollbar-gutter", "stable");
  const gutterStyle = $derived(
    supportsScrollbarGutter ? "scrollbar-gutter: stable;" : `right: ${scrollbarWidth}px;`,
  );

  function updateScrollbarWidth() {
    if (!supportsScrollbarGutter && textareaEl) {
      const computedStyle = window.getComputedStyle(textareaEl);
      const borderLeft = parseFloat(computedStyle.borderLeftWidth) || 0;
      const borderRight = parseFloat(computedStyle.borderRightWidth) || 0;
      const width = textareaEl.offsetWidth - textareaEl.clientWidth - (borderLeft + borderRight);
      scrollbarWidth = Math.max(0, width);
    }
  }
  let suggestions = $state<Suggestion[]>([]);
  let loraAutocompleteActive = $state(false);
  let loraSuggestions = $state<LoraAutocompleteMatch[]>([]);
  let loraCategoryFilterId = $state<string | null>(null);
  let loraContext = $state<LoraAutocompleteContext | null>(null);
  let selectedIndex = $state(0);
  let showSuggestions = $state(false);
  let dropdownTop = $state(0);
  let dropdownLeft = $state(0);
  let suggestionTimer: ReturnType<typeof setTimeout> | null = null;

  const DROPDOWN_WIDTH = 320; // w-80
  const DROPDOWN_MAX_HEIGHT = 240; // max-h-60
  const VIEWPORT_MARGIN = 8;
  const PANEL_GAP = 8;
  const SUGGEST_DEBOUNCE_MS = 60;

  // Undo/redo stacks for autocomplete insertions
  let undoStack = $state<string[]>([]);
  let redoStack = $state<string[]>([]);
  let categoryFilter = $state<number | null>(null);
  let selectionStart = $state(0);
  let selectionEnd = $state(0);
  const hasSelection = $derived(selectionStart !== selectionEnd);
  // The +0.05/-0.05 buttons can numerically adjust A1111/NAI/InvokeAI numeric
  // forms and plain text, but not recognized-but-non-numeric forms (InvokeAI
  // emphasis marks, NAI brace wrap) — grey them out for those.
  const canAdjustWeight = $derived(
    hasSelection && !isNonNumericWeightSelection(value.substring(selectionStart, selectionEnd)),
  );

  // Estimated CLIP tokens for the current prompt, gauged against the 75-token
  // chunk boundary the text encoder splits on.
  const tokenCount = $derived(estimatePromptTokens(stripPromptComments(value)));

  // Find / replace (Ctrl+F, Ctrl+H) inside this box.
  let findOpen = $state(false);

  // Related tags for the selected tag: Danbooru statistics and the gallery.
  let relatedOpen = $state(false);
  let relatedLoading = $state(false);
  let relatedResult = $state<RelatedTags | null>(null);
  let relatedError = $state<string | null>(null);
  /** End of the tag the panel was opened for, where picked tags go. */
  let relatedAnchor = 0;
  const promptTags = $derived(relatedOpen ? promptTagSet(value) : new Set<string>());

  async function openRelated() {
    if (!textareaEl || !hasSelection) return;
    const selected = value.substring(selectionStart, selectionEnd);
    const tag = normalizePromptTag(selected.split(/[,\n]/)[0] ?? "");
    relatedOpen = true;
    relatedAnchor = selectionEnd;
    relatedError = null;
    if (!tag) {
      relatedResult = null;
      relatedError = locale.t("generation.prompt.related_pick_tag");
      return;
    }
    if (relatedResult?.tag === tag) return;
    relatedLoading = true;
    relatedResult = null;
    try {
      relatedResult = await relatedTags(tag);
    } catch (e) {
      relatedError = e instanceof Error ? e.message : String(e);
    } finally {
      relatedLoading = false;
    }
  }

  function addRelated(tag: RelatedTag) {
    if (promptTags.has(tag.name)) return;
    undoStack = [...undoStack, value];
    redoStack = [];
    const next = insertTagAfter(value, Math.min(relatedAnchor, value.length), formatTagForPrompt(tag.name));
    value = next.value;
    relatedAnchor = next.caret;
    requestAnimationFrame(() => {
      textareaEl?.focus();
      textareaEl?.setSelectionRange(next.caret, next.caret);
      syncSelectionRange();
    });
  }

  /** Chip colour by Danbooru category, the autocomplete dropdown's hues. */
  function relatedChipClass(category: number): string {
    return `${CATEGORY_COLORS[category] ?? CATEGORY_COLORS[0]} border-neutral-700`;
  }
  let replaceOpen = $state(false);
  let findQuery = $state("");
  let replaceText = $state("");
  let findCaseSensitive = $state(false);
  let findIndex = $state(0);
  let findInputEl = $state<HTMLInputElement | null>(null);
  const findRanges = $derived(findOpen ? findMatches(value, findQuery, findCaseSensitive) : []);
  const currentFind = $derived(findRanges.length === 0 ? -1 : Math.min(findIndex, findRanges.length - 1));
  const commentRanges = $derived(findCommentRanges(value));

  function openFind(withReplace: boolean) {
    if (!textareaEl) return;
    const selected = value.substring(textareaEl.selectionStart, textareaEl.selectionEnd);
    if (selected && !selected.includes("\n")) findQuery = selected;
    findOpen = true;
    replaceOpen = withReplace;
    findIndex = 0;
    // tick, not a frame: keys typed right after Ctrl+F must land in the find box.
    void tick().then(() => {
      findInputEl?.focus();
      findInputEl?.select();
    });
  }

  function closeFind() {
    findOpen = false;
    replaceOpen = false;
    textareaEl?.focus();
  }

  function stepFind(delta: number) {
    if (findRanges.length === 0) return;
    findIndex = (currentFind + delta + findRanges.length) % findRanges.length;
    revealFind();
  }

  /** Scroll the textarea so the current match is in view. */
  function revealFind() {
    requestAnimationFrame(() => {
      const range = findRanges[currentFind];
      if (!textareaEl || !range) return;
      const lineHeight = 20;
      const line = value.slice(0, range[0]).split("\n").length - 1;
      const target = line * lineHeight;
      if (target < textareaEl.scrollTop || target > textareaEl.scrollTop + textareaEl.clientHeight - lineHeight) {
        textareaEl.scrollTop = Math.max(0, target - textareaEl.clientHeight / 2);
        syncScroll();
      }
    });
  }

  function replaceCurrent() {
    const range = findRanges[currentFind];
    if (!range) return;
    undoStack = [...undoStack, value];
    redoStack = [];
    value = value.slice(0, range[0]) + replaceText + value.slice(range[1]);
    // The next match now sits where this one was, so the index stays.
  }

  function replaceAll() {
    if (findRanges.length === 0) return;
    undoStack = [...undoStack, value];
    redoStack = [];
    value = replaceAllMatches(value, findQuery, replaceText, findCaseSensitive);
    findIndex = 0;
  }

  function handleFindKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      closeFind();
    } else if (e.key === "Enter") {
      e.preventDefault();
      stepFind(e.shiftKey ? -1 : 1);
    } else if ((e.ctrlKey || e.metaKey) && (e.key === "f" || e.key === "h")) {
      e.preventDefault();
      replaceOpen = e.key === "h" ? true : replaceOpen;
    }
  }

  function handleReplaceKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      closeFind();
    } else if (e.key === "Enter") {
      e.preventDefault();
      if ((e.ctrlKey || e.metaKey) && e.altKey) replaceAll();
      else replaceCurrent();
    }
  }
  const tokenLimit = $derived(promptTokenLimit(tokenCount));
  const tokenOverflow = $derived(tokenCount > CLIP_CHUNK_SIZE);

  const categoryOptions = $derived([
    { value: null, label: locale.t("generation.prompt.category_all") },
    { value: 0, label: locale.t("generation.prompt.category_general") },
    { value: 1, label: locale.t("generation.prompt.category_artist") },
    { value: 3, label: locale.t("generation.prompt.category_copyright") },
    { value: 4, label: locale.t("generation.prompt.category_character") },
    { value: 5, label: locale.t("generation.prompt.category_meta") },
  ]);

  const CATEGORY_COLORS: Record<number, string> = {
    0: "text-indigo-300",   // general
    1: "text-red-400",      // artist
    3: "text-purple-400",   // copyright
    4: "text-green-400",    // character
    5: "text-orange-400",   // meta
  };

  function formatCount(count: number): string {
    return locale.formatCompactCount(count);
  }

  function formatTagCount(tag: { p: number; b?: number }): string {
    if (tag.b) return `<${tag.b === 1 ? 50 : tag.b}`;
    return formatCount(tag.p);
  }

  function getCurrentTagFragment(): {
    fragment: string;
    start: number;
    end: number;
    trimmedStart: number;
    trimmedEnd: number;
    /** The tag name alone, inside any weight syntax around it (see findTagCore). */
    coreStart: number;
    coreEnd: number;
  } | null {
    if (!textareaEl) return null;
    const pos = textareaEl.selectionStart;
    const text = value;

    // Scheduling, preset, LoRA, and region blocks use commas inside their syntax.
    const inertRange = findPromptInertRangeContaining(text, pos);
    if (inertRange) {
      const token = text.substring(inertRange.start, inertRange.end);
      const leadingWhitespace = token.match(/^\s*/)?.[0].length ?? 0;
      const trailingWhitespace = token.match(/\s*$/)?.[0].length ?? 0;
      const trimmedStart = inertRange.start + leadingWhitespace;
      const trimmedEnd = Math.max(trimmedStart, inertRange.end - trailingWhitespace);
      const fragment = text.substring(trimmedStart, trimmedEnd);
      return {
        fragment,
        start: inertRange.start,
        end: inertRange.end,
        trimmedStart,
        trimmedEnd,
        coreStart: trimmedStart,
        coreEnd: trimmedEnd,
      };
    }

    // Find the start of the current tag (after the last comma or newline before cursor)
    let start = Math.max(text.lastIndexOf(",", pos - 1), text.lastIndexOf("\n", pos - 1)) + 1;
    // Find the end of the current tag (next comma or newline after cursor, or end of string).
    // Newlines delimit tags too — otherwise accepting a suggestion on its own line would
    // replace everything up to the next comma, swallowing tags on the lines below.
    let end = text.length;
    const commaEnd = text.indexOf(",", pos);
    if (commaEnd !== -1) end = commaEnd;
    const newlineEnd = text.indexOf("\n", pos);
    if (newlineEnd !== -1 && newlineEnd < end) end = newlineEnd;

    const token = text.substring(start, end);
    const leadingWhitespace = token.match(/^\s*/)?.[0].length ?? 0;
    const trailingWhitespace = token.match(/\s*$/)?.[0].length ?? 0;
    const trimmedStart = start + leadingWhitespace;
    const trimmedEnd = Math.max(trimmedStart, end - trailingWhitespace);
    const fragment = text.substring(trimmedStart, trimmedEnd);
    const core = findTagCore(text, trimmedStart, trimmedEnd);

    return { fragment, start, end, trimmedStart, trimmedEnd, coreStart: core.start, coreEnd: core.end };
  }

  function updateSuggestions() {
    if (!tagAssist) {
      showSuggestions = false;
      suggestions = [];
      loraAutocompleteActive = false;
      loraSuggestions = [];
      loraContext = null;
      return;
    }
    const pos = textareaEl?.selectionStart ?? 0;

    if (autocomplete.enabled) {
      const ctx = findLoraAutocompleteContext(value, pos);
      if (ctx) {
        const availableLoras =
          generation.mode === "video"
            ? h3UserLoraChoices(
                models.h3VideoLoras,
                generation.videoTurboEnabled ? generation.videoTurboLora : null,
              )
            : models.imageLorasFor(generation.modelFamily);
        const activeIds =
          loraCategoryFilterId && modelCategories.categories.some((c) => c.id === loraCategoryFilterId)
            ? [loraCategoryFilterId]
            : [];
        loraAutocompleteActive = true;
        loraContext = ctx;
        suggestions = [];
        loraSuggestions = filterLoraAutocomplete(
          availableLoras,
          ctx.query,
          modelCategories.categories,
          modelCategories.assignments,
          activeIds,
          Math.max(autocomplete.maxResults, 30),
        );
        selectedIndex = 0;
        showSuggestions =
          loraSuggestions.length > 0 ||
          modelCategories.categories.length > 0 ||
          ctx.query.length > 0;
        if (showSuggestions) {
          positionDropdown();
        }
        return;
      }
    }

    loraAutocompleteActive = false;
    loraSuggestions = [];
    loraContext = null;

    const result = getCurrentTagFragment();

    // The caret has to be on the tag name itself: inside a weight opener like
    // `1.2::` there is nothing to complete yet, and past a closer like `::` or
    // `}` the tag is finished, so Enter must not swap it for a suggestion.
    if (!result || pos < result.coreStart || pos > result.coreEnd) {
      showSuggestions = false;
      suggestions = [];
      return;
    }

    // Search based on text from tag start to cursor position (supports mid-prompt editing)
    let searchFragment = value.substring(result.coreStart, pos).replace(/\s+$/, "");

    // Strip scheduling tag syntax so autocomplete works inside scheduling blocks
    // MooshieUI: <from:0.2>tag</from>, <to:0.8>tag</to>, <range:0.2:0.8>tag</range>
    // SwarmUI:   <fromto[0.5]:before, after>
    searchFragment = searchFragment
      .replace(new RegExp(`^${SYNTAX_ANGLE_LOOKBEHIND}<(?:from|to|range):[\\d.]+(?::[\\d.]+)?>`, "i"), "")
      .replace(/<\/(?:from|to|range)>$/i, "")
      .replace(new RegExp(`^${SYNTAX_ANGLE_LOOKBEHIND}<fromto\\[[\\d.]+\\]:`, "i"), "")
      .replace(/>$/i, "");

    if (searchFragment.length < 1) {
      showSuggestions = false;
      suggestions = [];
      return;
    }

    // Skip only while typing an in-progress weight expression like `(tag:1.2`.
    // Anchoring to the caret (no closing paren, ending at the number) means a
    // completed `(tag:1.2)` followed by a fresh tag still autocompletes.
    if (/^\([^)]*:\d[\d.]*$/.test(value.substring(result.trimmedStart, pos).trimEnd())) {
      showSuggestions = false;
      suggestions = [];
      return;
    }

    const tagResults: Suggestion[] = autocomplete.search(searchFragment, autocomplete.maxResults, categoryFilter);
    // LoRA keywords have no tag category, so they only show under "All".
    const keywordResults: Suggestion[] =
      suggestLoraKeywords && autocomplete.enabled && autocomplete.loraKeywordsEnabled && categoryFilter === null
        ? loraKeywords.match(searchFragment, autocomplete.maxResults).map((kw) => ({
            n: kw.word,
            c: -1,
            p: 0,
            loraFile: kw.lora,
            loraLabel: kw.label,
          }))
        : [];
    if (keywordResults.length > 0) {
      const keywordKeys = new Set(keywordResults.map((kw) => normalizeKeyword(kw.n)));
      suggestions = [
        ...keywordResults,
        ...tagResults.filter((tag) => !keywordKeys.has(normalizeKeyword(tag.n))),
      ].slice(0, autocomplete.maxResults);
    } else {
      suggestions = tagResults;
    }
    selectedIndex = 0;
    showSuggestions = suggestions.length > 0;

    if (showSuggestions) {
      positionDropdown();
    }
  }

  function positionDropdown() {
    if (!textareaEl) return;
    const rect = textareaEl.getBoundingClientRect();
    const viewportWidth = window.innerWidth;
    const viewportHeight = window.innerHeight;
    const textareaCenterX = rect.left + rect.width / 2;
    const isLeftPanel = textareaCenterX < viewportWidth / 2;

    const minLeft = VIEWPORT_MARGIN;
    const maxLeft = Math.max(VIEWPORT_MARGIN, viewportWidth - VIEWPORT_MARGIN - DROPDOWN_WIDTH);
    const desiredDropdownLeft = isLeftPanel
      ? rect.right + PANEL_GAP
      : rect.left - DROPDOWN_WIDTH - PANEL_GAP;
    dropdownLeft = Math.min(Math.max(desiredDropdownLeft, minLeft), maxLeft);

    const minTop = VIEWPORT_MARGIN;
    const maxTop = Math.max(VIEWPORT_MARGIN, viewportHeight - VIEWPORT_MARGIN - DROPDOWN_MAX_HEIGHT);
    const desiredDropdownTop = rect.top;
    dropdownTop = Math.min(Math.max(desiredDropdownTop, minTop), maxTop);
  }

  function acceptLoraSuggestion(match: LoraAutocompleteMatch) {
    if (!textareaEl) return;
    const ctx = findLoraAutocompleteContext(value, textareaEl.selectionStart) ?? loraContext;
    if (!ctx) return;

    undoStack = [...undoStack, value];
    redoStack = [];

    const before = value.slice(0, ctx.replaceStart);
    const after = value.slice(ctx.replaceEnd);
    const inserted = formatLoraInsertion(match.name, ctx.hasTrailingWeight);
    const needsCommaSuffix = !ctx.hasTrailingWeight && !/^\s*,/.test(after);
    const suffix = needsCommaSuffix ? ", " : "";

    value = before + inserted + suffix + after;
    showSuggestions = false;
    loraAutocompleteActive = false;
    loraSuggestions = [];
    loraContext = null;

    const cursorPos = (before + inserted + suffix).length;
    requestAnimationFrame(() => {
      textareaEl?.focus();
      textareaEl?.setSelectionRange(cursorPos, cursorPos);
      syncSelectionRange();
    });
  }

  function acceptSuggestion(tag: Suggestion) {
    const result = getCurrentTagFragment();
    if (!result || !textareaEl) return;

    // Push current value to undo stack before modifying
    undoStack = [...undoStack, value];
    redoStack = [];

    // Only the tag name is replaced. A weight opener before it and a closer
    // after it (`-2::`, `::`, `{`, `}`, `:1.2)`) stay where they are.
    const before = value.substring(0, result.coreStart);
    const closing = value.substring(result.coreEnd, result.end);
    const after = value.substring(result.end);
    // LoRA keywords go in verbatim, the same as the LoRA gallery's trigger-word
    // chips: underscores and brackets can be part of the trigger token.
    const rawTagText = tag.loraFile ? tag.n : formatTagForPrompt(tag.n);

    // Detect scheduling wrapper in the current fragment and preserve it
    // MooshieUI XML syntax: <from:0.2>tag</from>
    const schedPrefixMatch = result.fragment.match(
      new RegExp(`^(${SYNTAX_ANGLE_LOOKBEHIND}<(from|to|range):[\\d.]+(?::[\\d.]+)?>)`, "i"),
    );
    const schedSuffixMatch = result.fragment.match(/(<\/(from|to|range)>)$/i);
    const schedPrefix = schedPrefixMatch?.[1] ?? "";
    const schedType = schedPrefixMatch?.[2] ?? "";
    // Auto-close if there's an open tag but no closing tag yet
    const schedSuffix = schedSuffixMatch?.[1] ?? (schedType ? `</${schedType}>` : "");
    // SwarmUI syntax: <fromto[0.5]:tag — preserve the prefix (no closing tag needed)
    const swarmPrefixMatch = !schedPrefix
      ? result.fragment.match(new RegExp(`^(${SYNTAX_ANGLE_LOOKBEHIND}<fromto\\[[\\d.]+\\]:)`, "i"))
      : null;
    const swarmPrefix = swarmPrefixMatch?.[1] ?? "";
    // Trailing > from SwarmUI second entry (e.g. "blue eyes>")
    const swarmSuffix = !schedSuffix && result.fragment.match(/>$/) ? ">" : "";
    const tagText = (schedPrefix || swarmPrefix) + rawTagText + (schedSuffix || swarmSuffix);

    const needsCommaSuffix = !/^\s*,/.test(after);
    const suffix = needsCommaSuffix ? ", " : "";

    value = before + tagText + closing + suffix + after;

    // Track it like a chip-inserted trigger word, so it is highlighted and
    // removed again when the LoRA is switched off. Only the positive prompt
    // (the instance that highlights LoRA words) is tracked.
    if (tag.loraFile && highlightLoraWords) {
      generation.recordInsertedLoraWord(tag.loraFile, tag.n);
      generation.saveSettings();
    }

    showSuggestions = false;

    // Set cursor position after the inserted tag (before trailing suffix)
    const cursorPos = (before + tagText + closing + suffix).length;
    requestAnimationFrame(() => {
      textareaEl?.focus();
      textareaEl?.setSelectionRange(cursorPos, cursorPos);
      syncSelectionRange();
    });
  }

  function syncSelectionRange() {
    if (!textareaEl) return;
    selectionStart = textareaEl.selectionStart;
    selectionEnd = textareaEl.selectionEnd;
  }

  function wrapSelection(braceKey: "brace" | "bracket") {
    if (!textareaEl || selectionStart === selectionEnd) return;
    const start = selectionStart;
    const end = selectionEnd;
    const selected = value.substring(start, end);

    if (braceKey === "bracket" && selected.startsWith("{") && selected.endsWith("}")) {
      undoStack = [...undoStack, value];
      redoStack = [];
      const inner = selected.slice(1, -1);
      value = value.substring(0, start) + inner + value.substring(end);
      requestAnimationFrame(() => {
        textareaEl?.focus();
        textareaEl?.setSelectionRange(start, start + inner.length);
        syncSelectionRange();
      });
      return;
    }

    if (braceKey === "brace" && selected.startsWith("[") && selected.endsWith("]")) {
      undoStack = [...undoStack, value];
      redoStack = [];
      const inner = selected.slice(1, -1);
      value = value.substring(0, start) + inner + value.substring(end);
      requestAnimationFrame(() => {
        textareaEl?.focus();
        textareaEl?.setSelectionRange(start, start + inner.length);
        syncSelectionRange();
      });
      return;
    }

    const open = braceKey === "brace" ? "{" : "[";
    const close = braceKey === "brace" ? "}" : "]";
    const wrapped = `${open}${selected}${close}`;
    undoStack = [...undoStack, value];
    redoStack = [];
    value = value.substring(0, start) + wrapped + value.substring(end);
    requestAnimationFrame(() => {
      textareaEl?.focus();
      textareaEl?.setSelectionRange(start, start + wrapped.length);
      syncSelectionRange();
    });
  }

  function adjustSelectedWeight(delta: number) {
    if (!textareaEl || !canAdjustWeight) return;
    undoStack = [...undoStack, value];
    redoStack = [];
    adjustWeight(delta, selectionStart, selectionEnd);
  }

  function undo() {
    if (undoStack.length === 0) return;
    redoStack = [...redoStack, value];
    const prev = undoStack[undoStack.length - 1];
    undoStack = undoStack.slice(0, -1);
    value = prev;
    requestAnimationFrame(syncSelectionRange);
  }

  function redo() {
    if (redoStack.length === 0) return;
    undoStack = [...undoStack, value];
    const next = redoStack[redoStack.length - 1];
    redoStack = redoStack.slice(0, -1);
    value = next;
    requestAnimationFrame(syncSelectionRange);
  }

  function handleKeydown(e: KeyboardEvent) {
    // Ctrl+/ comments out (or back in) the lines the selection touches.
    if (shortcuts.matches("prompt.toggle_comment", e) && textareaEl) {
      e.preventDefault();
      undoStack = [...undoStack, value];
      redoStack = [];
      const result = toggleLineComments(value, textareaEl.selectionStart, textareaEl.selectionEnd);
      value = result.value;
      requestAnimationFrame(() => {
        textareaEl?.setSelectionRange(result.selectionStart, result.selectionEnd);
        syncSelectionRange();
      });
      return;
    }
    if (shortcuts.matches("prompt.find", e)) {
      e.preventDefault();
      openFind(false);
      return;
    }
    if (shortcuts.matches("prompt.replace", e)) {
      e.preventDefault();
      openFind(true);
      return;
    }
    if (e.key === "Escape" && findOpen && !showSuggestions) {
      e.preventDefault();
      findOpen = false;
      replaceOpen = false;
      return;
    }

    // Undo/redo for autocomplete: Ctrl+Z / Ctrl+Y
    if ((e.ctrlKey || e.metaKey) && e.key === "z" && !e.shiftKey) {
      if (undoStack.length > 0) {
        e.preventDefault();
        undo();
        return;
      }
    }
    if ((e.ctrlKey || e.metaKey) && (e.key === "y" || (e.key === "z" && e.shiftKey))) {
      if (redoStack.length > 0) {
        e.preventDefault();
        redo();
        return;
      }
    }

    // Tag weight adjustment: Ctrl+Up/Down on selected text
    const weightUp = shortcuts.matches("prompt.weight_up", e);
    const weightDown = !weightUp && shortcuts.matches("prompt.weight_down", e);
    if ((weightUp || weightDown) && textareaEl) {
      const start = textareaEl.selectionStart;
      const end = textareaEl.selectionEnd;
      if (start !== end && !isNonNumericWeightSelection(value.substring(start, end))) {
        e.preventDefault();
        // Push current value to undo stack before modifying
        undoStack = [...undoStack, value];
        redoStack = [];
        adjustWeight(weightUp ? 0.05 : -0.05, start, end);
        return;
      }
    }

    // NAI-style bracket weighting: { / } wraps selection to increase, [ / ] to decrease.
    // If selected text is already wrapped in {} and user presses [ or ], strip {}s first.
    if ((e.key === "{" || e.key === "}" || e.key === "[" || e.key === "]") && textareaEl) {
      const start = textareaEl.selectionStart;
      const end = textareaEl.selectionEnd;
      if (start !== end) {
        e.preventDefault();
        const braceKey = (e.key === "{" || e.key === "}") ? "brace" : "bracket";
        wrapSelection(braceKey);
        return;
      }
    }

    // Autocomplete navigation
    if (showSuggestions) {
      const count = loraAutocompleteActive ? loraSuggestions.length : suggestions.length;
      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (count > 0) selectedIndex = (selectedIndex + 1) % count;
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        if (count > 0) selectedIndex = (selectedIndex - 1 + count) % count;
        return;
      }
      if (e.key === "Tab" || (e.key === "Enter" && !e.ctrlKey && !e.metaKey && !e.shiftKey)) {
        if (loraAutocompleteActive) {
          const hit = loraSuggestions[selectedIndex];
          if (hit) {
            e.preventDefault();
            acceptLoraSuggestion(hit);
          }
          return;
        }
        if (suggestions[selectedIndex]) {
          e.preventDefault();
          acceptSuggestion(suggestions[selectedIndex]);
        }
        return;
      }
      if (e.key === "Enter" && e.shiftKey) {
        // Let Shift+Enter insert a newline (default textarea behavior)
        showSuggestions = false;
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        showSuggestions = false;
        return;
      }
    }
  }

  function adjustWeight(delta: number, start: number, end: number) {
    if (!textareaEl) return;
    const selected = value.substring(start, end);

    // Edit the number in place for A1111 (tag:w), NAI N::tag::, and InvokeAI
    // (tag)N; wrap plain text, in NovelAI syntax when a NovelAI model is
    // selected. Returns null for recognized-but-non-numeric
    // forms (emphasis marks, brace wrap) — the buttons grey out for those, but
    // guard here too in case Ctrl+Up/Down reaches it.
    const newText = adjustWeightText(selected, delta, { novelai: generation.isNovelAi });
    if (newText === null) return;

    value = value.substring(0, start) + newText + value.substring(end);

    // Re-select the full weighted text
    requestAnimationFrame(() => {
      textareaEl?.focus();
      textareaEl?.setSelectionRange(start, start + newText.length);
      syncSelectionRange();
    });
  }

  function scheduleUpdateSuggestions() {
    if (suggestionTimer !== null) {
      clearTimeout(suggestionTimer);
    }
    suggestionTimer = setTimeout(() => {
      suggestionTimer = null;
      updateSuggestions();
    }, SUGGEST_DEBOUNCE_MS);
  }

  function handleInput() {
    redoStack = [];
    syncSelectionRange();
    scheduleUpdateSuggestions();
  }

  function handleClick() {
    requestAnimationFrame(() => {
      syncSelectionRange();
      scheduleUpdateSuggestions();
    });
  }

  function handleBlur() {
    if (suggestionTimer !== null) {
      clearTimeout(suggestionTimer);
      suggestionTimer = null;
    }

    // Delay to allow click on suggestion to fire first
    setTimeout(() => {
      showSuggestions = false;
    }, 200);
  }

  // Words inserted into the prompt via an enabled LoRA's trigger-word chip or
  // its custom trigger (each comma piece of it),
  // lowercased for case-insensitive matching against the raw prompt text.
  const activeLoraWords = $derived(
    highlightLoraWords
      ? new Set(
          generation.loras
            .filter((l) => l.enabled && l.name)
            .flatMap((l) => [...(l.insertedWords ?? []), ...triggerParts(loraTriggers.get(l.name))])
            .map((w) => w.trim().toLowerCase())
            .filter(Boolean),
        )
      : new Set<string>(),
  );

  // Reactive: detect if current value has scheduling tags, inline preset tokens, or LoRA trigger words
  const showBackdrop = $derived(
    hasSchedulingTags(value) ||
      hasPresetTokens(value) ||
      hasLoraWordInPrompt(value, activeLoraWords) ||
      commentRanges.length > 0 ||
      findRanges.length > 0,
  );

  // Reactive: render highlighted HTML for the backdrop overlay
  const highlightedHtml = $derived(
    showBackdrop
      ? renderHighlightedPrompt(value, promptPresets.slugs, activeLoraWords, {
          comments: commentRanges,
          finds: findRanges,
          currentFind,
        })
      : "",
  );
  const clickableSegments = $derived(
    tagAssist && autocomplete.clickableOverlayEnabled ? getPromptClickableSegments(value) : [],
  );
  const showClickableOverlay = $derived(
    tagAssist && autocomplete.clickableOverlayEnabled && clickableSegments.length > 0,
  );

  /** One painted box. Coordinates are relative to the mirror's border box, unscrolled. */
  interface HighlightRect {
    left: number;
    top: number;
    width: number;
    height: number;
  }
  /** A tag and the boxes covering it — more than one when it straddles a line break. */
  interface HighlightGroup {
    segment: PromptClickableSegment;
    rects: HighlightRect[];
  }
  let highlightGroups = $state<HighlightGroup[]>([]);

  // Exclude the token under the caret only when there's no active selection.
  const spellcheckCaret = $derived(selectionStart === selectionEnd ? selectionStart : -1);
  // Natural-language models are not spellchecked: their prompts are prose, so
  // nearly every phrase would be flagged. NovelAI gets its own dialect, which
  // knows V5's tokens and syntax on top of the Danbooru taglist.
  const spellcheckDialect = $derived<SpellcheckDialect | null>(
    generation.promptStyle === "prose" ? null : generation.promptStyle === "novelai" ? "novelai" : "danbooru",
  );
  const spellcheckActive = $derived(
    tagAssist && autocomplete.spellcheckEnabled && spellcheckDialect !== null,
  );
  const spellcheckRanges = $derived(
    spellcheckActive && spellcheckDialect
      ? getUnknownTagRanges(value, (n) => autocomplete.isKnownTag(n), spellcheckCaret, spellcheckDialect)
      : [],
  );
  const showSpellcheckOverlay = $derived(spellcheckActive && spellcheckRanges.length > 0);
  const spellcheckPieces = $derived(
    showSpellcheckOverlay ? buildSpellcheckPieces(value.length, spellcheckRanges) : [],
  );

  // Dismiss the right-click suggestion menu on any prompt edit: its items close over
  // fixed offsets, so editing the prompt while it is open would splice at stale positions.
  // Only `value` may trigger this — reading spellMenuVisible reactively would make opening
  // the menu (which sets it true) re-run the effect and immediately close it again.
  $effect(() => {
    void value;
    untrack(() => {
      if (spellMenuVisible) spellMenuVisible = false;
    });
  });

  /** The mirror holds the whole prompt as one text node; that node is the layout source. */
  function mirrorTextNode(): Text | null {
    const node = clickMirrorEl?.firstChild ?? null;
    return node && node.nodeType === Node.TEXT_NODE ? (node as Text) : null;
  }

  /**
   * Measure where each clickable tag actually sits and store the boxes to paint.
   *
   * The overlay used to draw one <span> per segment directly over the textarea. Splitting
   * the mirrored text into separate inline boxes makes the engine accumulate advance
   * widths per box instead of across the whole run, so at some container widths it picks
   * different line-break points than the textarea does — and from the first divergent
   * break onwards every hover box was drawn a line down and hundreds of pixels sideways.
   * The mirror is now a single unbroken text node, which cannot break differently, and
   * the boxes are painted separately from Range rectangles measured against it.
   */
  function measureHighlights() {
    const node = mirrorTextNode();
    if (!node || !clickMirrorEl) {
      highlightGroups = [];
      return;
    }
    // Store unscrolled coordinates relative to the mirror's border box, so scrolling
    // only has to translate the paint layer instead of re-measuring every tag.
    const origin = clickMirrorEl.getBoundingClientRect();
    const dx = clickMirrorEl.scrollLeft - origin.left;
    const dy = clickMirrorEl.scrollTop - origin.top;
    const range = document.createRange();
    const groups: HighlightGroup[] = [];
    for (const segment of clickableSegments) {
      // The mirror can still hold the previous value for a frame after an edit.
      if (!segment.clickable || segment.end > node.length) continue;
      range.setStart(node, segment.start);
      range.setEnd(node, segment.end);
      const rects: HighlightRect[] = [];
      for (const box of range.getClientRects()) {
        if (box.width <= 0 || box.height <= 0) continue;
        rects.push({
          left: box.left + dx,
          top: box.top + dy,
          width: box.width,
          height: box.height,
        });
      }
      if (rects.length > 0) groups.push({ segment, rects });
    }
    highlightGroups = groups;
  }

  /**
   * Press on a clickable tag. A plain click selects the whole tag (a second
   * click on a selected tag places the caret instead), but pressing and
   * dragging selects text like anywhere else in the box, and Shift extends
   * the selection. The overlay sits above the textarea, so the drag is done
   * here rather than by the browser.
   */
  function handleClickableSegmentMouseDown(event: MouseEvent, segment: PromptClickableSegment) {
    if (!textareaEl || !segment.clickable) return;
    // Right-click is handled via oncontextmenu; don't clobber the selection here.
    if (event.button !== 0) return;

    event.preventDefault();
    event.stopPropagation();
    if (suggestionTimer !== null) {
      clearTimeout(suggestionTimer);
      suggestionTimer = null;
    }
    showSuggestions = false;
    suggestions = [];
    textareaEl.focus();

    const textarea = textareaEl;
    const pressCaret = caretAtPoint(event.clientX, event.clientY);
    if (event.shiftKey && pressCaret >= 0) {
      const anchor = textarea.selectionDirection === "backward" ? textarea.selectionEnd : textarea.selectionStart;
      selectRange(anchor, pressCaret);
      return;
    }

    const startX = event.clientX;
    const startY = event.clientY;
    let dragging = false;
    const onMove = (e: MouseEvent) => {
      if (!dragging && Math.hypot(e.clientX - startX, e.clientY - startY) < 4) return;
      dragging = true;
      const caret = caretAtPoint(e.clientX, e.clientY);
      if (pressCaret >= 0 && caret >= 0) selectRange(pressCaret, caret);
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      if (!dragging) clickSegment(segment, startX, startY);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  function selectRange(anchor: number, focus: number) {
    if (!textareaEl) return;
    if (focus < anchor) textareaEl.setSelectionRange(focus, anchor, "backward");
    else textareaEl.setSelectionRange(anchor, focus, "forward");
    syncSelectionRange();
  }

  function clickSegment(segment: PromptClickableSegment, clientX: number, clientY: number) {
    if (!textareaEl) return;
    // Second click on an already-selected segment: place the caret at the exact
    // clicked character instead of re-selecting the whole segment. The first click
    // keeps the whole-segment select (the weight-button workflow).
    if (textareaEl.selectionStart === segment.start && textareaEl.selectionEnd === segment.end) {
      const caret = getCaretFromPoint(segment, clientX, clientY);
      if (caret >= 0) {
        textareaEl.setSelectionRange(caret, caret);
        syncSelectionRange();
        return;
      }
      // Caret unresolved: fall through to whole-segment select (still usable).
    }
    textareaEl.setSelectionRange(segment.start, segment.end);
    syncSelectionRange();
  }

  /**
   * Viewport point to a caret offset anywhere in the text, measured on the
   * click mirror like `getCaretFromPoint`. The mirror is never scrolled, so
   * the point is moved by the textarea's scroll first. Lines run top to
   * bottom, so a binary search finds the line and a short scan the column.
   */
  function caretAtPoint(clientX: number, clientY: number): number {
    const node = mirrorTextNode();
    if (!node || !textareaEl) return -1;
    const x = clientX + textareaEl.scrollLeft;
    const y = clientY + textareaEl.scrollTop;
    const text = node.data;
    const n = text.length;
    if (n === 0) return 0;
    const range = document.createRange();
    const box = (i: number): DOMRect | null => {
      range.setStart(node, i);
      range.setEnd(node, i + 1);
      for (const r of range.getClientRects()) if (r.height > 0) return r;
      return null;
    };
    // First character whose line ends below the point.
    let lo = 0;
    let hi = n;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      let j = mid;
      let b: DOMRect | null = null;
      while (j < n && !(b = box(j))) j++;
      if (!b) hi = mid;
      else if (b.bottom <= y) lo = j + 1;
      else hi = mid;
    }
    if (lo >= n) return n;
    let line: DOMRect | null = null;
    for (let i = lo; i < n; i++) {
      if (text[i] === "\n") return i;
      const b = box(i);
      if (!b) continue;
      if (!line) line = b;
      else if (b.top >= line.bottom) return i;
      if (x < b.left + b.width / 2) return i;
    }
    return n;
  }

  /**
   * Map a viewport point to an absolute character offset inside `segment`.
   *
   * A Range over [i, i+1) on the mirror gives the exact box of a single character, so
   * walking the segment's characters resolves the caret without document hit testing —
   * which would have to see through the `pointer-events: none` mirror. Segments are
   * single tags, so the scan is short. Returns -1 when the point is on none of the
   * lines the segment occupies (the caller falls back to selecting the whole segment).
   */
  function getCaretFromPoint(
    segment: PromptClickableSegment,
    clientX: number,
    clientY: number,
  ): number {
    const node = mirrorTextNode();
    if (!node || segment.end > node.length) return -1;
    // The mirror is never scrolled; move the point into its coordinates.
    clientX += textareaEl?.scrollLeft ?? 0;
    clientY += textareaEl?.scrollTop ?? 0;
    const range = document.createRange();
    let caret = -1;
    for (let i = segment.start; i < segment.end; i++) {
      range.setStart(node, i);
      range.setEnd(node, i + 1);
      const box = range.getClientRects()[0];
      if (!box) continue;
      if (clientY < box.top || clientY >= box.bottom) continue;
      caret = clientX < box.left + box.width / 2 ? i : i + 1;
      // Past the right edge of this glyph the caret can still move on; stop once the
      // point falls within it, so the last matching character on the line wins.
      if (clientX < box.right) break;
    }
    return caret;
  }

  /**
   * Right-click on a clickable tag. With nothing selected, the tag is selected
   * so Copy has something to take; an unknown tag also gets its suggestions.
   */
  function handleClickableSegmentContextMenu(event: MouseEvent, segment: PromptClickableSegment) {
    if (!textareaEl) return;
    if (textareaEl.selectionStart === textareaEl.selectionEnd) {
      textareaEl.focus();
      textareaEl.setSelectionRange(segment.start, segment.end);
      syncSelectionRange();
    }
    const piece = spellcheckActive
      ? spellcheckPieces.find(
          (p) => p.unknown && p.name !== null && p.start === segment.start && p.end === segment.end,
        )
      : undefined;
    openPromptMenu(event, piece ?? null);
  }

  /**
   * Right-click anywhere in the textarea. WebView2/Chromium moves the caret to
   * the click point before `contextmenu` fires (and keeps a selection the click
   * lands inside), so a collapsed caret is hit-tested against unknown tags.
   */
  function handleTextareaContextMenu(event: MouseEvent) {
    if (!textareaEl) return;
    const caret = textareaEl.selectionStart;
    const collapsed = caret === textareaEl.selectionEnd;
    const piece = spellcheckActive && collapsed
      ? spellcheckPieces.find((p) => p.unknown && p.name !== null && caret >= p.start && caret <= p.end)
      : undefined;
    openPromptMenu(event, piece ?? null);
  }

  /**
   * The prompt box's own right-click menu: spelling suggestions for an
   * unknown tag (when there is one under the click), then Cut, Copy, Paste and
   * Select all. It replaces the native menu everywhere in the box, because the
   * tag overlay is not part of the textarea and got no native menu at all.
   */
  function openPromptMenu(event: MouseEvent, piece: SpellcheckPiece | null) {
    if (!textareaEl) return;
    event.preventDefault();
    event.stopPropagation();
    const items: ContextMenuItem[] = piece ? spellSuggestionItems(piece) : [];
    const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? "\u2318" : "Ctrl+";
    const start = textareaEl.selectionStart;
    const end = textareaEl.selectionEnd;
    const hasSelection = end > start;
    items.push(
      {
        label: locale.t("common.cut"),
        hint: `${mod}X`,
        disabled: !hasSelection,
        separator: items.length > 0,
        action: () => void cutSelection(start, end),
      },
      {
        label: locale.t("common.copy"),
        hint: `${mod}C`,
        disabled: !hasSelection,
        action: () => void writeClipboardText(value.slice(start, end)),
      },
      {
        label: locale.t("common.paste"),
        hint: `${mod}V`,
        action: () => void pasteAt(start, end),
      },
      {
        label: locale.t("common.select_all"),
        hint: `${mod}A`,
        action: () => {
          textareaEl?.focus();
          textareaEl?.setSelectionRange(0, value.length);
          syncSelectionRange();
        },
      },
    );
    spellMenuItems = items;
    spellMenuX = event.clientX;
    spellMenuY = event.clientY;
    spellMenuVisible = true;
  }

  async function cutSelection(start: number, end: number) {
    if (end <= start) return;
    if (await writeClipboardText(value.slice(start, end))) replaceRange(start, end, "");
  }

  async function pasteAt(start: number, end: number) {
    const text = await readClipboardText();
    if (text === null) {
      // The webview would not hand the clipboard over; the shortcut still works.
      textareaEl?.focus();
      return;
    }
    replaceRange(start, end, text);
  }

  function replaceRange(start: number, end: number, replacement: string) {
    if (!textareaEl) return;
    undoStack = [...undoStack, value];
    redoStack = [];
    const before = value.substring(0, start);
    const after = value.substring(end);
    value = before + replacement + after;
    const caret = before.length + replacement.length;
    requestAnimationFrame(() => {
      textareaEl?.focus();
      textareaEl?.setSelectionRange(caret, caret);
      syncSelectionRange();
    });
  }

  /** Suggestions for an unknown tag; selects the tag so the target is visible. */
  function spellSuggestionItems(piece: SpellcheckPiece): ContextMenuItem[] {
    if (!textareaEl || !piece.name) return [];
    textareaEl.focus();
    textareaEl.setSelectionRange(piece.start, piece.end);
    syncSelectionRange();

    // NovelAI interaction tags keep their source# / target# / mutual# prefix:
    // only the action after it is looked up and replaced.
    const prefix = spellcheckDialect === "novelai" ? (piece.name.match(/^\s*(?:source|target|mutual)#\s*/i)?.[0] ?? "") : "";
    const suggestions = autocomplete.suggestSimilar(piece.name.slice(prefix.length));
    if (suggestions.length === 0) {
      return [
        {
          label: locale.t("generation.prompt.spellcheck_no_suggestions"),
          disabled: true,
          action: () => {},
        },
      ];
    }
    return suggestions.map((tag) => ({
      label: tag.n.replace(/_/g, " "),
      // Keep the weight around the tag (`1.2::name::`, `{name}`) and swap the name only.
      action: () => {
        const core = findTagCore(value, piece.start, piece.end);
        replaceRange(core.start, core.end, prefix.trim() + formatTagForPrompt(tag.n));
      },
    }));
  }

  function syncScroll() {
    if (!textareaEl) return;
    if (backdropEl) {
      backdropEl.scrollTop = textareaEl.scrollTop;
      backdropEl.scrollLeft = textareaEl.scrollLeft;
    }
    // The click mirror is deliberately not scrolled: it paints nothing, and Range
    // rectangles come from layout, so they are correct for text below the fold too.
    // It could not track the textarea anyway — a textarea is inline-level, so the
    // wrapper the mirror fills is a few pixels taller and clamps scrollTop lower.
    if (spellcheckOverlayEl) {
      spellcheckOverlayEl.scrollTop = textareaEl.scrollTop;
      spellcheckOverlayEl.scrollLeft = textareaEl.scrollLeft;
    }
    // The highlight boxes hold unscrolled coordinates, so the layer translates instead.
    overlayScrollTop = textareaEl.scrollTop;
    overlayScrollLeft = textareaEl.scrollLeft;
  }

  // Restore saved height and persist future resize changes via ResizeObserver.
  let resizeObserver: ResizeObserver | null = null;
  $effect(() => {
    if (!textareaEl) return;

    // Restore saved height on mount if storageKey is provided.
    if (storageKey) {
      const saved = localStorage.getItem(storageKey);
      if (saved) {
        textareaEl.style.height = saved;
        resizeStyle = `height: ${saved};`;
      }
    }

    // Observe future user-driven resizes.
    resizeObserver?.disconnect();
    resizeObserver = new ResizeObserver(() => {
      if (!textareaEl) return;
      if (storageKey) {
        const h = textareaEl.style.height;
        if (h && h !== "" && h !== "0px") {
          localStorage.setItem(storageKey, h);
          resizeStyle = `height: ${h};`;
        }
      }
      updateScrollbarWidth();
      measureHighlights();
    });
    resizeObserver.observe(textareaEl);
  });

  // Keep scrollbar width, scroll position and highlight geometry in step with the text.
  // Measuring inside rAF lets Svelte flush the mirror first; the reads there are
  // untracked, so the dependencies this effect needs are listed explicitly.
  $effect(() => {
    void value;
    void clickableSegments;
    void clickMirrorEl;
    requestAnimationFrame(() => {
      updateScrollbarWidth();
      syncScroll();
      measureHighlights();
    });
  });

  // Text metrics also change when the webfont swaps in and when the UI font scale is
  // changed (`--font-scale` on the root element). Neither resizes the textarea's own
  // box, so the ResizeObserver above never fires for them and the boxes would go stale.
  $effect(() => {
    let cancelled = false;
    void document.fonts?.ready.then(() => {
      if (!cancelled) measureHighlights();
    });
    const rootObserver = new MutationObserver(() => measureHighlights());
    rootObserver.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["style"],
    });
    return () => {
      cancelled = true;
      rootObserver.disconnect();
    };
  });

  onDestroy(() => {
    if (suggestionTimer !== null) {
      clearTimeout(suggestionTimer);
      suggestionTimer = null;
    }
    resizeObserver?.disconnect();
  });

  /** Teleport overlays to body so fixed positioning escapes panel overflow/transform containers. */
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  // Portalled dropdown nodes cannot rely on delegated listeners, so bind directly.
  function bindCategoryButton(node: HTMLButtonElement, value: number | null) {
    const offMouseDown = on(node, "mousedown", (e) => e.preventDefault());
    const offClick = on(node, "click", () => {
      categoryFilter = value;
    });
    return {
      update(nextValue: number | null) {
        value = nextValue;
      },
      destroy() {
        offMouseDown();
        offClick();
      },
    };
  }

  function bindSuggestionButton(node: HTMLButtonElement, initial: { tag: Suggestion; index: number }) {
    let current = initial;
    const offMouseDown = on(node, "mousedown", (e) => {
      e.preventDefault();
      acceptSuggestion(current.tag);
    });
    const offMouseEnter = on(node, "mouseenter", () => {
      selectedIndex = current.index;
    });
    return {
      update(next: { tag: Suggestion; index: number }) {
        current = next;
      },
      destroy() {
        offMouseDown();
        offMouseEnter();
      },
    };
  }

  function bindLoraCategoryButton(node: HTMLButtonElement, value: string | null) {
    const offMouseDown = on(node, "mousedown", (e) => e.preventDefault());
    const offClick = on(node, "click", () => {
      loraCategoryFilterId = value === null ? null : (loraCategoryFilterId === value ? null : value);
    });
    return {
      update(nextValue: string | null) {
        value = nextValue;
      },
      destroy() {
        offMouseDown();
        offClick();
      },
    };
  }

  function bindLoraSuggestionButton(
    node: HTMLButtonElement,
    initial: { match: LoraAutocompleteMatch; index: number },
  ) {
    let current = initial;
    const offMouseDown = on(node, "mousedown", (e) => {
      e.preventDefault();
      acceptLoraSuggestion(current.match);
    });
    const offMouseEnter = on(node, "mouseenter", () => {
      selectedIndex = current.index;
    });
    return {
      update(next: { match: LoraAutocompleteMatch; index: number }) {
        current = next;
      },
      destroy() {
        offMouseDown();
        offMouseEnter();
      },
    };
  }

  $effect(() => {
    if (!showSuggestions) return;
    const reposition = () => positionDropdown();
    window.addEventListener("scroll", reposition, true);
    window.addEventListener("resize", reposition);
    return () => {
      window.removeEventListener("scroll", reposition, true);
      window.removeEventListener("resize", reposition);
    };
  });

  $effect(() => {
    // Only re-run when categoryFilter or loraCategoryFilterId changes; avoid re-tracking value/showSuggestions
    // (handleInput already drives updateSuggestions on typing).
    categoryFilter;
    loraCategoryFilterId;
    untrack(() => {
      if (showSuggestions) {
        updateSuggestions();
      }
    });
  });

  $effect(() => {
    // Reset the category filter whenever the panel closes so a fresh tag always
    // starts from "all". Otherwise a category chosen for one tag stays active and
    // silently hides the panel for later tags with no match in it (issue #342).
    if (!showSuggestions) {
      categoryFilter = null;
      loraCategoryFilterId = null;
      loraAutocompleteActive = false;
      loraSuggestions = [];
      loraContext = null;
    }
  });
</script>

<div class="relative">
  {#if findOpen}
    <div class="mb-1 space-y-1 rounded-lg border border-neutral-700 bg-neutral-900 p-1.5" role="search">
      <div class="flex items-center gap-1">
        <input
          bind:this={findInputEl}
          bind:value={findQuery}
          oninput={() => (findIndex = 0)}
          onkeydown={handleFindKeydown}
          placeholder={locale.t('generation.prompt.find_placeholder')}
          aria-label={locale.t('generation.prompt.find_placeholder')}
          class="min-w-0 flex-1 rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100 placeholder-neutral-500 focus:border-indigo-500 focus:outline-none"
        />
        <span class="shrink-0 tabular-nums text-[10px] {findQuery && findRanges.length === 0 ? 'text-red-400' : 'text-neutral-500'}">
          {findRanges.length === 0 ? (findQuery ? locale.t('generation.prompt.find_none') : "") : `${currentFind + 1}/${findRanges.length}`}
        </span>
        <button
          type="button"
          class="shrink-0 rounded px-1.5 py-1 text-[10px] font-semibold {findCaseSensitive ? 'bg-indigo-500/20 text-indigo-200' : 'text-neutral-400 hover:text-neutral-100'}"
          title={locale.t('generation.prompt.find_case')}
          aria-label={locale.t('generation.prompt.find_case')}
          aria-pressed={findCaseSensitive}
          onclick={() => (findCaseSensitive = !findCaseSensitive)}
        >Aa</button>
        <button
          type="button"
          class="shrink-0 rounded px-1 py-1 text-neutral-400 hover:text-neutral-100 disabled:opacity-30"
          disabled={findRanges.length === 0}
          title={locale.t('generation.prompt.find_prev')}
          aria-label={locale.t('generation.prompt.find_prev')}
          onclick={() => stepFind(-1)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m18 15-6-6-6 6"/></svg>
        </button>
        <button
          type="button"
          class="shrink-0 rounded px-1 py-1 text-neutral-400 hover:text-neutral-100 disabled:opacity-30"
          disabled={findRanges.length === 0}
          title={locale.t('generation.prompt.find_next')}
          aria-label={locale.t('generation.prompt.find_next')}
          onclick={() => stepFind(1)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>
        </button>
        <button
          type="button"
          class="shrink-0 rounded px-1 py-1 text-neutral-400 hover:text-neutral-100"
          title={locale.t('generation.prompt.find_replace_toggle')}
          aria-label={locale.t('generation.prompt.find_replace_toggle')}
          aria-expanded={replaceOpen}
          onclick={() => (replaceOpen = !replaceOpen)}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6"/><path d="M20 4 10 14"/><path d="M4 10v10h10"/></svg>
        </button>
        <button
          type="button"
          class="shrink-0 rounded px-1 py-1 text-neutral-400 hover:text-neutral-100"
          title={locale.t('generation.prompt.find_close')}
          aria-label={locale.t('generation.prompt.find_close')}
          onclick={closeFind}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>
        </button>
      </div>
      {#if replaceOpen}
        <div class="flex items-center gap-1">
          <input
            bind:value={replaceText}
            onkeydown={handleReplaceKeydown}
            placeholder={locale.t('generation.prompt.replace_placeholder')}
            aria-label={locale.t('generation.prompt.replace_placeholder')}
            class="min-w-0 flex-1 rounded border border-neutral-700 bg-neutral-800 px-2 py-1 text-xs text-neutral-100 placeholder-neutral-500 focus:border-indigo-500 focus:outline-none"
          />
          <button
            type="button"
            class="shrink-0 rounded border border-neutral-700 px-2 py-1 text-[10px] text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 disabled:opacity-30"
            disabled={findRanges.length === 0}
            onclick={replaceCurrent}
          >{locale.t('generation.prompt.replace_one')}</button>
          <button
            type="button"
            class="shrink-0 rounded border border-neutral-700 px-2 py-1 text-[10px] text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 disabled:opacity-30"
            disabled={findRanges.length === 0}
            onclick={replaceAll}
          >{locale.t('generation.prompt.replace_all')}</button>
        </div>
      {/if}
    </div>
  {/if}
  <div class="relative">
    {#if showBackdrop}
      <div
        bind:this={backdropEl}
        class="absolute inset-0 pointer-events-none overflow-hidden rounded-lg {textBoxTypography} whitespace-pre-wrap break-words border border-transparent"
        style="color: transparent; z-index: 0; {gutterStyle}"
      >{@html highlightedHtml}</div>
    {/if}

    <textarea
      {id}
      aria-label={ariaLabel}
      bind:this={textareaEl}
      bind:value
      spellcheck={false}
      {placeholder}
      {rows}
      class="w-full border border-neutral-700 rounded-lg {textBoxTypography} text-neutral-100 placeholder-neutral-500 resize-y focus:outline-none focus:border-indigo-500 transition-colors break-words {minHeight} {showBackdrop ? 'bg-transparent' : 'bg-neutral-800'}"
      style="position: relative; z-index: 1; scrollbar-gutter: stable; {resizeStyle}{showBackdrop ? 'caret-color: #e5e5e5;' : ''}"
      onkeydown={handleKeydown}
      oninput={handleInput}
      onclick={handleClick}
        onselect={syncSelectionRange}
        onkeyup={syncSelectionRange}
      onblur={handleBlur}
      onscroll={syncScroll}
      oncontextmenu={handleTextareaContextMenu}
    ></textarea>

    {#if showClickableOverlay}
      <!--
        Measurement mirror. One unbroken text node, so it cannot pick different line
        breaks than the textarea (per-segment spans could, and did). Nothing is drawn
        here: the boxes are painted by the sibling layer below from Range rectangles
        measured against this text, which keeps them glued to the real glyphs.
      -->
      <div
        bind:this={clickMirrorEl}
        aria-hidden="true"
        class="absolute inset-0 overflow-hidden rounded-lg {textBoxTypography} whitespace-pre-wrap break-words border border-transparent select-none"
        style="pointer-events: none; color: transparent; z-index: 2; {gutterStyle}"
      >{value}</div>

      <div
        aria-hidden="true"
        class="absolute inset-0 overflow-hidden rounded-lg"
        style="pointer-events: none; z-index: 2;"
      >
        <div
          style="position: absolute; left: 0; top: 0; transform: translate({-overlayScrollLeft}px, {-overlayScrollTop}px);"
        >
          {#each highlightGroups as group (group.segment.start + ':' + group.segment.end + ':' + group.segment.kind)}
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
              class="group"
              onmousedown={(event) => handleClickableSegmentMouseDown(event, group.segment)}
              oncontextmenu={(event) => handleClickableSegmentContextMenu(event, group.segment)}
            >
              {#each group.rects as rect, i (i)}
                <!-- A tag split across a line break paints one box per line; grouping
                     them means hovering either fragment lights the whole tag. -->
                <div
                  class="absolute pointer-events-auto cursor-pointer rounded-[4px] transition-colors {selectionStart === group.segment.start && selectionEnd === group.segment.end
                    ? group.segment.kind === 'weighted'
                      ? 'bg-amber-400/28 shadow-[inset_0_0_0_1px_rgba(252,211,77,0.8),0_0_10px_rgba(251,191,36,0.35)]'
                      : 'bg-indigo-400/24 shadow-[inset_0_0_0_1px_rgba(165,180,252,0.8),0_0_10px_rgba(129,140,248,0.35)]'
                    : group.segment.kind === 'weighted'
                      ? 'bg-amber-500/16 group-hover:bg-amber-500/22 shadow-[inset_0_0_0_1px_rgba(245,158,11,0.4)] group-hover:shadow-[inset_0_0_0_1px_rgba(251,191,36,0.55)]'
                      : 'group-hover:bg-indigo-500/18 group-hover:shadow-[inset_0_0_0_1px_rgba(129,140,248,0.5)]'}"
                  style="left: {rect.left}px; top: {rect.top}px; width: {rect.width}px; height: {rect.height}px;"
                ></div>
              {/each}
            </div>
          {/each}
        </div>
      </div>
    {/if}

    {#if showSpellcheckOverlay}
      <div
        bind:this={spellcheckOverlayEl}
        aria-hidden="true"
        class="absolute inset-0 overflow-hidden rounded-lg {textBoxTypography} whitespace-pre-wrap break-words border border-transparent select-none"
        style="pointer-events: none; color: transparent; z-index: 3; {gutterStyle}"
      >
        {#each spellcheckPieces as piece (piece.start + ':' + piece.end)}
          {#if piece.unknown}
            <span
              class="underline decoration-wavy decoration-red-500 underline-offset-2"
              style="color: transparent; text-decoration-skip-ink: none;"
            >{value.slice(piece.start, piece.end)}</span>
          {:else}
            <span style="color: transparent;">{value.slice(piece.start, piece.end)}</span>
          {/if}
        {/each}
      </div>
    {/if}
  </div>

  <!-- Contextual selection controls below the box + right-aligned token count so the textarea never shifts on select. -->
  <div class="mt-1 flex min-h-4 flex-wrap items-center gap-1">
    {#if hasSelection || relatedOpen}
      <button
        type="button"
        disabled={!canAdjustWeight}
        class={toolbarButtonClass}
        title={canAdjustWeight ? locale.t('generation.prompt.weight_up') : locale.t('generation.prompt.weight_select_hint')}
        onmousedown={(e) => e.preventDefault()}
        onclick={() => adjustSelectedWeight(0.05)}
      >
        +0.05
      </button>
      <button
        type="button"
        disabled={!canAdjustWeight}
        class={toolbarButtonClass}
        title={canAdjustWeight ? locale.t('generation.prompt.weight_down') : locale.t('generation.prompt.weight_select_hint')}
        onmousedown={(e) => e.preventDefault()}
        onclick={() => adjustSelectedWeight(-0.05)}
      >
        -0.05
      </button>
      <button
        type="button"
        disabled={!hasSelection}
        class={toolbarButtonClass}
        title={hasSelection ? locale.t('generation.prompt.wrap_stronger') : locale.t('generation.prompt.weight_select_hint')}
        onmousedown={(e) => e.preventDefault()}
        onclick={() => wrapSelection("brace")}
      >
        &#123;&#125;
      </button>
      <button
        type="button"
        disabled={!hasSelection}
        class={toolbarButtonClass}
        title={hasSelection ? locale.t('generation.prompt.wrap_weaker') : locale.t('generation.prompt.weight_select_hint')}
        onmousedown={(e) => e.preventDefault()}
        onclick={() => wrapSelection("bracket")}
      >
        []
      </button>
      <button
        type="button"
        disabled={!hasSelection}
        class="shrink-0 rounded border px-1.5 py-0.5 text-[10px] transition-colors disabled:opacity-40 disabled:cursor-not-allowed {relatedOpen ? 'border-indigo-500 text-indigo-300 bg-indigo-500/10' : 'border-neutral-700 bg-neutral-900 text-neutral-300 enabled:hover:border-indigo-500 enabled:hover:text-indigo-200'}"
        title={hasSelection ? locale.t('generation.prompt.related_title') : locale.t('generation.prompt.weight_select_hint')}
        onmousedown={(e) => e.preventDefault()}
        onclick={() => { void openRelated(); }}
      >
        {locale.t('generation.prompt.related')}
      </button>
    {/if}
    <span
      class="ml-auto shrink-0 tabular-nums text-[10px] {tokenOverflow ? 'text-amber-400' : 'text-neutral-500'}"
      title={locale.t('generation.prompt.tokens_tip')}
    >{tokenCount}/{tokenLimit}</span>
  </div>

  {#if relatedOpen}
    <div class="mt-1 rounded-lg border border-neutral-700 bg-neutral-900 p-2 text-[11px]" role="region" aria-label={locale.t('generation.prompt.related_title')}>
      <div class="mb-1.5 flex items-center gap-2">
        <span class="text-neutral-400">{locale.t('generation.prompt.related_for')}</span>
        {#if relatedResult}<span class="truncate font-medium text-neutral-200">{relatedResult.tag}</span>{/if}
        {#if relatedLoading}<span class="text-neutral-500">{locale.t('generation.prompt.related_loading')}</span>{/if}
        <button
          type="button"
          class="ml-auto rounded px-1.5 text-neutral-500 hover:bg-neutral-800 hover:text-neutral-200"
          aria-label={locale.t('generation.prompt.related_close')}
          title={locale.t('generation.prompt.related_close')}
          onmousedown={(e) => e.preventDefault()}
          onclick={() => (relatedOpen = false)}
        >&times;</button>
      </div>
      {#if relatedError}
        <p class="text-amber-400">{relatedError}</p>
      {/if}
      {#if relatedResult}
        {#each [
          { key: 'danbooru', label: locale.t('generation.prompt.related_danbooru'), tags: relatedResult.danbooru, note: relatedResult.danbooru_error },
          { key: 'gallery', label: locale.t('generation.prompt.related_gallery', { count: String(relatedResult.gallery_images) }), tags: relatedResult.gallery, note: null },
        ] as section (section.key)}
          <div class="mt-1">
            <span class="mb-1 block text-[10px] uppercase tracking-wide text-neutral-500">{section.label}</span>
            {#if section.tags.length > 0}
              <div class="flex flex-wrap gap-1">
                {#each section.tags as tag (tag.name)}
                  {@const used = promptTags.has(tag.name)}
                  <button
                    type="button"
                    class="rounded border bg-neutral-800/60 px-1.5 py-0.5 transition-colors {relatedChipClass(tag.category)} {used ? 'opacity-35 cursor-default' : 'hover:bg-neutral-700'}"
                    title={used ? locale.t('generation.prompt.related_in_prompt') : locale.t('generation.prompt.related_add')}
                    disabled={used}
                    onmousedown={(e) => e.preventDefault()}
                    onclick={() => addRelated(tag)}
                  >{tag.name}{#if section.key === 'gallery'}<span class="ml-1 text-neutral-500">{tag.score}</span>{/if}</button>
                {/each}
              </div>
            {:else}
              <p class="text-neutral-500">{section.note ?? locale.t('generation.prompt.related_none')}</p>
            {/if}
          </div>
        {/each}
      {/if}
    </div>
  {/if}

  {#if showSuggestions}
    <div
      use:portal
      class="fixed z-[200] w-80 max-h-60 overflow-y-auto bg-neutral-800 border border-neutral-600 rounded-lg shadow-xl"
      style="top: {dropdownTop}px; left: {dropdownLeft}px;"
    >
      {#if loraAutocompleteActive}
        <div class="sticky top-0 z-10 border-b border-neutral-700 bg-neutral-800/95 p-2 backdrop-blur-sm">
          <div class="flex flex-wrap items-center gap-1">
            <span class="mr-1 text-[10px] font-medium uppercase tracking-wide text-neutral-400">
              {locale.t("generation.prompt.lora_autocomplete_title")}
            </span>
            {#if modelCategories.categories.length > 0}
              <button
                type="button"
                class="rounded-full border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {loraCategoryFilterId === null
                  ? 'border-indigo-500/60 bg-indigo-500/15 text-indigo-200'
                  : 'border-neutral-700 text-neutral-400 hover:border-neutral-500 hover:text-neutral-200'}"
                use:bindLoraCategoryButton={null}
              >
                {locale.t("model_categories.filter_all")}
              </button>
              {#each modelCategories.categories as cat (cat.id)}
                {@const active = loraCategoryFilterId === cat.id}
                <button
                  type="button"
                  class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {active
                    ? 'font-medium'
                    : 'border-neutral-700 text-neutral-300 hover:border-neutral-500'}"
                  style={active ? `background-color: ${cat.color}; border-color: ${cat.color}; color: ${categoryContrastText(cat.color)};` : ''}
                  use:bindLoraCategoryButton={cat.id}
                >
                  {#if !active}
                    <span class="h-1.5 w-1.5 shrink-0 rounded-full" style="background-color: {cat.color};" aria-hidden="true"></span>
                  {/if}
                  <span class="max-w-24 truncate">{cat.name}</span>
                </button>
              {/each}
            {/if}
          </div>
        </div>
        {#if loraSuggestions.length === 0}
          <div class="px-3 py-3 text-center text-xs text-neutral-500">
            {locale.t("generation.prompt.lora_autocomplete_empty")}
          </div>
        {:else}
          {#each loraSuggestions as match, i (match.name)}
            <button
              type="button"
              class="w-full text-left px-3 py-1.5 text-xs flex flex-col gap-0.5 transition-colors cursor-pointer
                {i === selectedIndex ? 'bg-indigo-600/40 text-white' : 'text-neutral-200 hover:bg-neutral-700'}"
              use:bindLoraSuggestionButton={{ match, index: i }}
            >
              <div class="flex items-center justify-between gap-2 min-w-0">
                <span class="truncate font-medium">{match.displayName}</span>
                {#if match.folder}
                  <span class="shrink-0 max-w-28 truncate text-[10px] text-neutral-400">{match.folder}</span>
                {/if}
              </div>
              {#if match.categories.length > 0}
                <div class="flex flex-wrap gap-1">
                  {#each match.categories as cat (cat.id)}
                    <span
                      class="inline-flex max-w-28 items-center truncate rounded-full px-1.5 py-px text-[9px] font-medium leading-tight"
                      style="background-color: {cat.color}; color: {categoryContrastText(cat.color)};"
                    >
                      {cat.name}
                    </span>
                  {/each}
                </div>
              {/if}
            </button>
          {/each}
        {/if}
      {:else}
        <div class="sticky top-0 z-10 border-b border-neutral-700 bg-neutral-800/95 p-2 backdrop-blur-sm">
          <div class="flex flex-wrap gap-1">
            {#each categoryOptions as option (option.value ?? "all")}
              <button
                type="button"
                class="rounded-full border px-2 py-0.5 text-[10px] transition-colors cursor-pointer {categoryFilter === option.value
                  ? 'border-indigo-500/60 bg-indigo-500/15 text-indigo-200'
                  : 'border-neutral-700 text-neutral-400 hover:border-neutral-500 hover:text-neutral-200'}"
                use:bindCategoryButton={option.value}
              >
                {option.label}
              </button>
            {/each}
          </div>
        </div>
        {#each suggestions as tag, i (tag.n)}
          <button
            type="button"
            class="w-full text-left px-3 py-1.5 text-sm flex items-center justify-between gap-2 transition-colors cursor-pointer
              {i === selectedIndex ? 'bg-indigo-600/40 text-white' : 'text-neutral-300 hover:bg-neutral-700'}"
            use:bindSuggestionButton={{ tag, index: i }}
          >
            {#if tag.loraFile}
              <span class="text-amber-300 truncate" title={locale.t("generation.prompt.lora_keyword_title", { lora: tag.loraLabel ?? tag.loraFile })}>
                {tag.n}
              </span>
              <span class="text-[10px] px-1.5 py-0.5 rounded border border-amber-500/40 bg-amber-500/10 text-amber-300 shrink-0">
                {locale.t("generation.prompt.lora_keyword_badge")}
              </span>
            {:else}
              <span class={CATEGORY_COLORS[tag.c] ?? "text-neutral-300"}>
                {formatTagForDisplay(tag.n)}
              </span>
              <span class="text-xs text-neutral-500 shrink-0">{formatTagCount(tag)}</span>
            {/if}
          </button>
        {/each}
      {/if}
    </div>
  {/if}
  <ContextMenu
    items={spellMenuItems}
    x={spellMenuX}
    y={spellMenuY}
    visible={spellMenuVisible}
    onclose={() => (spellMenuVisible = false)}
  />
</div>
