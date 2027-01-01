import { autocomplete } from "./autocomplete.svelte.js";
import { generation, createNovelAiCharacter, type NovelAiSettings } from "./generation.svelte.js";
import { enhancerSessions } from "./enhancerSessions.svelte.js";
import { enhanceRecipes } from "./enhanceRecipes.svelte.js";
import { gallery } from "./gallery.svelte.js";
import { locale } from "./locale.svelte.js";
import { novelai } from "./novelai.svelte.js";
import { savedCharacters, type SavedCharacter } from "./savedCharacters.svelte.js";
import { userScopedKey } from "../utils/ipc.js";
import type { OpenRouterRecoveryKind } from "../utils/openrouterUi.js";
import { parseCharacterChatResponse } from "../utils/characterChat.js";
import { recipePromptFingerprint } from "../utils/enhanceRecipes.js";
import { stripPromptComments } from "../utils/promptComments.js";
import { joinPromptBoxes } from "../utils/promptSanitize.js";
import {
  attachCharacterPreciseReferences,
  pruneUnrelatedAttachedCharacterReferences,
  reconcileUntaggedDirectorReferences,
  removeDirectorReferencesByImages,
  restoreDirectorReferences,
} from "../utils/characterPreciseRef.js";
import {
  cancelActiveStitchPr,
  runEnhanceStitchPr,
  type StitchPrSlotInput,
} from "../utils/enhanceStitchPr.js";
import {
  buildStitchCacheKey,
  classifyStitchSlotCanon,
  computeLeftToRightOrder,
  fnv1a64Hex,
  isAllDirectCanonCast,
  resolveCharacterStitchSource,
  resolveEnhanceBoxCharacters,
  type ResolvedCharacterStitchSource,
} from "../utils/enhanceStitchPrLogic.js";
import {
  effectiveCharacterPreciseReferences,
  matchCharacterCardsInText,
  outputCharacterSlotCapacity,
} from "../utils/characterPreciseRefLogic.js";
import {
  NAI_REF_STYLE,
  NOVELAI_MAX_DIRECTOR_REFERENCES,
  naiV5Variant,
  novelAiMaxCharacters,
  novelAiReferenceBaseType,
} from "../utils/novelaiModels.js";
import { NAI_VARIANT_BUDGET } from "../utils/naiPrompt.js";
import { parseNaiResponse } from "../utils/naiParse.js";
import type { NaiParsedResponse } from "../utils/naiParse.js";
import type { EnhancerFlow, SessionTurn } from "../utils/enhancerSession.js";
import {
  hasLivePromptContent,
  livePromptFingerprint,
  shouldAutoIncludeCurrent,
  splitReply,
  type LivePromptSnapshot,
} from "../utils/enhanceChat.js";
import { resolveNaiLanguage } from "../utils/naiLanguage.js";
import {
  findOutfitOverlaps,
  isolateOutfits,
  keepTagIn,
  withOppositeOutfitUc,
  positionFromX,
  type OutfitFields,
} from "../utils/naiOutfits.js";
import type { NovelAiCharacter, NovelAiDirectorReference } from "../types/index.js";
import type { NaiVariant } from "../utils/naiPrompt.js";
import type { NaiCanonPriority } from "../utils/naiSavedCharacters.js";
import type { NaiLanguage } from "../utils/naiLanguage.js";
import type { PendingLearnedFact } from "../utils/characterMemory.js";
import type { GenericiseCurrentPrompt, GenericiseSource } from "../utils/enhanceGenericise.js";

/**
 * The Enhance chat: a conversation with the prompt assistant in a modal chat
 * window opened from the prompt box, for every image model (`general`), NovelAI V5 (`nai`) and
 * video (`h3`). Each flow keeps its own conversation, which is the persistent
 * Enhance session (`enhancerSessions`): what the window shows is exactly what is
 * sent back to the model as history.
 *
 * Every answer is still a prompt in the target model's own format, and the
 * model may talk back in a reply alongside it, or with a reply alone when the
 * user only asked something. Nothing is written to the prompt box until the
 * user applies an answer. The general and H3 answers replace (or append to)
 * the prompt box in one click. A V5 answer touches the base prompt, the
 * undesired content and every character box at once, so besides a one-click
 * Apply it opens the per-field review: a diff with a checkbox per field, where
 * only the ticked rows are written, so hand-written character work is never
 * discarded unseen.
 *
 * A feature store, so depending on `generation` is allowed. Nothing may depend
 * on this one in the other direction. It holds no reference to the prompt
 * assistant: `utils/enhanceChatRunner.ts` makes the calls, so this stays plain
 * state over the conversation and the review.
 */

/** Which part of the window is showing: the conversation, a V5 answer's per-field review, learned memory review, or concept recipes. */
export type EnhanceChatView = "chat" | "review" | "memory" | "recipes";

export type EnhanceFlow = "nai" | "general" | "h3" | "character";

const CHARACTER_CHAT_KEY = "mooshieui.characterChat.v1";
const MAX_CHARACTER_CHAT_TURNS = 20;
const MAX_CHARACTER_CHATS = 25;

function loadCharacterChatSessions(): Record<string, SessionTurn[]> {
  if (typeof localStorage === "undefined") return {};
  try {
    const raw = localStorage.getItem(userScopedKey(CHARACTER_CHAT_KEY));
    if (!raw) return {};
    const data = JSON.parse(raw);
    if (!data || typeof data !== "object" || Array.isArray(data)) return {};
    const out: Record<string, SessionTurn[]> = {};
    for (const [id, list] of Object.entries(data)) {
      if (!id || !Array.isArray(list)) continue;
      const valid = list
        .filter(
          (t): t is SessionTurn =>
            !!t && typeof t.user === "string" && typeof t.assistant === "string" && typeof t.at === "number",
        )
        .slice(-MAX_CHARACTER_CHAT_TURNS);
      if (valid.length > 0) out[id] = valid;
    }
    return out;
  } catch {
    return {};
  }
}

function saveCharacterChatSessions(sessions: Record<string, SessionTurn[]>): void {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(userScopedKey(CHARACTER_CHAT_KEY), JSON.stringify(sessions));
  } catch (e) {
    console.warn("[enhanceChat] could not save character chat sessions", e);
  }
}

/** One reviewable field: what is there now, what the rewrite proposes. */
export interface NaiEnhanceRow {
  before: string;
  after: string;
  selected: boolean;
}

export interface NaiEnhanceCharacterRow extends NaiEnhanceRow {
  /**
   * Index into `novelaiSettings.characters`, or null when the rewrite invented
   * a character the user does not have a slot for yet.
   */
  targetIndex: number | null;
  /**
   * True for a box the rewrite dropped, where `after` is empty and applying the
   * row deletes the slot outright.
   *
   * A rewrite that comes back with fewer characters than the user has boxes
   * open has written a base prompt for the smaller cast, so a box left behind
   * puts a character in the image that nothing in the prompt asked for. It is
   * offered as a ticked row rather than cleared silently, because the box may
   * hold work the user tuned by hand.
   */
  removes: boolean;
  /** The box's own undesired content now, and what applying the row writes there. */
  ucBefore: string;
  ucAfter: string;
  /** Saved character ID bound to this character box (null when unsaved/removed). */
  sourceCharacterId: string | null;
  /** Optional LLM classification for whether this box depicts a direct canon character. */
  canonCharacter?: boolean | null;
}

export interface StitchSlotPreview {
  boxIndex: number;
  characterId: string | null;
  label: string;
  card: SavedCharacter | null;
  hasCardPr: boolean;
  guideEnabled: boolean;
  guideRefCount: number;
  isDirectCanon: boolean;
  canonTag: string | null;
  stitchSource: ResolvedCharacterStitchSource | null;
  reusesImage: boolean;
}

export interface StitchPlanPreview {
  slots: StitchSlotPreview[];
  allDirectCanon: boolean;
  cacheKey: string | null;
  cachedHit: boolean;
}

export interface NaiEnhancePending {
  variant: NaiVariant;
  language: NaiLanguage;
  /** Soft token budget for this variant, for the modal's bar. */
  budget: number;
  /** A `NOTE:` line from the rewrite, usually "this did not fit in Curated". */
  note: string;
  /** Validator problems that survived the retry. Advisory only. */
  problems: string[];
  /**
   * Ways a saved canon character's card differs from canon, from the
   * rewrite's CANON field. Non-empty puts the keep saved / use canon choice
   * on the review.
   */
  canon: string[];
  base: NaiEnhanceRow;
  uc: NaiEnhanceRow;
  characters: NaiEnhanceCharacterRow[];
  /** Saved character IDs matched on this answer whose PR images can be attached. */
  characterRefIds: string[];
  /** Subset of `characterRefIds` currently ticked to attach on Apply. */
  selectedCharacterRefIds: string[];
  /** The chat answer this review came from, marked applied when it is. Absent for Isolate outfits. */
  answerAt?: number;
  /** Run once when the rewrite is applied: saves what it learned to memory. */
  onApplied?: () => void;
  /** True when applying should preserve active Precise References on the generation panel. */
  preserveActiveRefs?: boolean;
  /** Generate left-to-right neutral shots on Apply and stitch into one temporary Character PR (2+ characters). */
  stitchPr: boolean;
  /** Saved character IDs whose own card PR images should not guide their neutral stitch shot. */
  disabledStitchGuideIds: string[];
}

/** Join main + extra prompt boxes with comments stripped, matching `prepareUserPrompts().rawPositive/rawNegative`. */
function joinedUserPrompt(main: string, extras: readonly { content: string }[]): string {
  return joinPromptBoxes([main, ...extras.map((b) => b.content)].map(stripPromptComments));
}

/** Rows whose text the outfit tools read and write: every box not being removed. */
function liveRows(p: NaiEnhancePending): number[] {
  return p.characters.flatMap((c, i) => (c.removes ? [] : [i]));
}

/** The pending rewrite's base, boxes and box UCs, in `liveRows` order. */
function outfitFields(p: NaiEnhancePending): OutfitFields {
  const rows = liveRows(p).map((i) => p.characters[i]);
  return { base: p.base.after, boxes: rows.map((r) => r.after), ucs: rows.map((r) => r.ucAfter) };
}

/**
 * Write outfit tool output back into the pending rows. A row whose text changed
 * is ticked, since the change is what the user just asked for.
 */
function withOutfitFields(p: NaiEnhancePending, f: OutfitFields): NaiEnhancePending {
  const rows = liveRows(p);
  const characters = p.characters.map((c, i) => {
    const k = rows.indexOf(i);
    if (k === -1) return c;
    const after = f.boxes[k];
    const ucAfter = f.ucs[k];
    if (after === c.after && ucAfter === c.ucAfter) return c;
    return { ...c, after, ucAfter, selected: true };
  });
  const base =
    f.base === p.base.after ? p.base : { ...p.base, after: f.base, selected: true };
  return { ...p, base, characters };
}

/** Placement words for each live row's box, from its grid position when positions are on. */
function rowPositions(p: NaiEnhancePending): (string | null)[] {
  const settings = generation.novelaiSettings;
  return liveRows(p).map((i) => {
    const target = p.characters[i].targetIndex;
    if (!settings.use_coords || target === null) return null;
    const box = settings.characters[target];
    return box ? positionFromX(box.center.x) : null;
  });
}

interface CurateSettingsSnapshot {
  effort: string;
  quality_toggle: boolean;
  quality_preset: number;
  uc_preset: number;
  sampler: string;
  noise_schedule: string;
  cfg_rescale: number;
  variety_plus: boolean;
}

interface UndoSnapshot {
  positivePrompt: string;
  negativePrompt: string;
  characters: NovelAiCharacter[];
  /** Precise Reference base64 strings attached by this Enhance apply so Undo removes only those. */
  addedDirectorRefImages?: string[];
  /** Stale auto-attached character references pruned on this Enhance apply, restored on Undo. */
  removedCharacterRefs?: NovelAiDirectorReference[];
  /** Present only when "Curate it" changed the generation settings too. */
  curate?: {
    checkpoint: string;
    steps: number;
    cfg: number;
    width: number;
    height: number;
    batchSize: number;
    /** Only the Curate-managed NovelAI fields so Undo never overwrites Precise References or Vibes. */
    novelaiFields: CurateSettingsSnapshot;
  };
}

/** How long the undo pill under the prompt box stays up after an apply. */
const UNDO_WINDOW_MS = 10000;

/**
 * How many reference images one rewrite may carry.
 *
 * Mirrors `MAX_VISION_IMAGES` in the Rust vision layer, which enforces it for
 * real: every image is inlined into the request body, and no provider reads a
 * long image list as carefully as a short one. Four is also as many thumbnails
 * as fit on one row of the chat composer without shrinking them past recognition.
 */
export const NAI_MAX_REFERENCES = 4;

/**
 * One attached image.
 *
 * `base64` is bare PNG payload with no `data:` prefix, already downscaled in
 * the browser by `fileToNovelAiBase64` -- the same helper the NovelAI reference
 * fields use, so a picked gallery image costs the same here as it does there.
 * `label` is the user's optional handle for it ("outfit"), which appears in the
 * manifest line of the user turn so they can name an image instead of counting
 * to it. Blank is the normal case and means the model refers to it by number.
 */
export interface NaiEnhanceReference {
  /** Stable across reorder-free edits, so `{#each}` keys do not remount inputs. */
  id: string;
  base64: string;
  label: string;
}

let referenceSeq = 0;

/** The session each Enhance flow keeps its conversation in. */
export function sessionFlowOf(flow: EnhanceFlow): EnhancerFlow {
  if (flow === "nai" || flow === "h3") return flow;
  return "enhance";
}

/** The Enhance flow for what is being generated right now. */
export function currentEnhanceFlow(): EnhanceFlow {
  if (generation.mode === "video") return "h3";
  return generation.isNovelAi && naiV5Variant(generation.checkpoint) ? "nai" : "general";
}

/** Options recorded when a request was triggered by the Genericise button. */
export interface GenericiseRequestOptions {
  explicitAnswerPrompt?: string | null;
  displayLabel?: string;
  resolvedSource?: GenericiseSource;
  currentSnapshot?: GenericiseCurrentPrompt;
}

/** What one request sent, kept so the answer can be asked for again. */
export interface ChatRequest {
  text: string;
  references: NaiEnhanceReference[];
  includeExisting?: boolean;
  genericise?: GenericiseRequestOptions;
}

/**
 * What only the answer that just arrived knows: the warnings, the V5 notes and
 * canon differences, and what applying it saves to memory. Held for this run
 * of the app; an answer reloaded from the saved session is its reply and
 * prompt alone, which is all Apply needs.
 */
export interface ChatAnswerMeta {
  /** An H3 format miss, or the idle-loop note. */
  notice?: { kind: "warning" | "info"; text: string } | null;
  /** V5: the rewrite's `NOTE:` line. */
  note?: string;
  /** V5: validator problems that survived the retry. */
  problems?: string[];
  /** V5: how saved canon characters differ from canon. Non-empty offers the redo choice. */
  canon?: string[];
  /** V5: the variant it was written for, and whether Curate it was on. */
  variant?: NaiVariant;
  language?: NaiLanguage;
  curate?: boolean;
  /** Run once when the answer is applied: saves what it learned to memory. */
  onApplied?: () => void;
  /** Bundled-model learned facts awaiting user review before saving. */
  pendingMemory?: PendingLearnedFact[];
  /** Save the user-approved subset of `pendingMemory`. */
  onSaveMemory?: (kept: PendingLearnedFact[]) => void;
  /** The request, for Retry and the canon redo. */
  request?: ChatRequest;
  /** ID of a Concept Recipe created directly from this chat reply. */
  createdRecipeId?: string;
  /** ID of a Concept Recipe updated directly from this chat reply. */
  updatedRecipeId?: string;
  /** Active/triggered Concept Recipes included when generating this answer. */
  appliedRecipes?: { id: string; name: string; slug: string }[];
  /** Saved character IDs detected in this answer or its prompt request. */
  matchedCharacterIds?: string[];
  /** Subset of matchedCharacterIds unchecked by the user for PR auto-attach on this answer. */
  disabledCharacterRefIds?: string[];
  /** Explicit per-box saved character ID bindings (indexed by CHAR n). */
  boxCharacterIds?: (string | null)[];
  /** Explicit per-box direct canon flags (indexed by CHAR n). */
  boxCharacterCanon?: (boolean | null)[];
  /** Stitch PR enabled for this 2+ character V5 answer. */
  stitchPr?: boolean;
  /** Saved character IDs whose card PR guide is unchecked for Stitch PR on this answer. */
  disabledStitchGuideIds?: string[];
  /** Saved character ID targeted by a direct character-chat answer. */
  characterTargetId?: string;
  /** How a direct character-chat proposal was applied to the card. */
  characterApplied?: "updated" | "variant";
  /** Keep active Precise References intact on Apply/Replace instead of pruning/auto-attaching. */
  preserveActiveRefs?: boolean;
  /** V5: clear omitted character box UCs instead of falling back to existing box UCs. */
  clearMissingCharacterUcs?: boolean;
  applied?: boolean;
}

/** One exchange as the window shows it. */
export interface ChatExchange {
  at: number;
  /** What the user sent, as the session stores it. */
  user: string;
  /** The model's words to the user. */
  reply: string;
  /** The prompt in the target format. Empty for a reply-only answer. */
  prompt: string;
  meta: ChatAnswerMeta | undefined;
}

export type EnhanceLength = "short" | "medium" | "detailed";

type LiveAppliedFingerprints = Record<"nai" | "general" | "h3", string | null>;

function emptyAppliedFingerprints(): LiveAppliedFingerprints {
  return { nai: null, general: null, h3: null };
}

interface ParkedTabChat {
  input: string;
  references: NaiEnhanceReference[];
  includeExisting: boolean;
  stitchPr: boolean;
  lastAppliedFingerprint: LiveAppliedFingerprints;
  error: { flow: EnhanceFlow; text: string; recovery?: OpenRouterRecoveryKind | null } | null;
  meta: Record<number, ChatAnswerMeta>;
}

class EnhanceChatStore {
  /** Which generation tab the active state belongs to. */
  activeTabId = $state<string | null>(null);
  /** Whether the chat window is showing. Closing it keeps the conversation and any answer on its way. */
  open = $state(false);
  view = $state<EnhanceChatView>("chat");
  /** Which conversation the window shows, picked from the model when it opens. */
  flow = $state<EnhanceFlow>("general");
  /** The message being typed. */
  input = $state("");
  /** The flow whose answer is on its way, or null when nothing is running. */
  busyFlow = $state<EnhanceFlow | null>(null);
  /** The message on its way, shown in the conversation until its answer lands. */
  sending = $state<{
    flow: EnhanceFlow;
    tabId: string | null;
    characterId?: string | null;
    text: string;
    references: NaiEnhanceReference[];
    restoreInput?: string;
    restoreIncludeExisting?: boolean;
  } | null>(null);
  /**
   * One-shot composer toggle: sends the live prompt boxes as an explicit
   * edit target on the next message, then resets. Auto-ticks when hand-edits
   * are detected after applying an Enhance answer.
   */
  includeExisting = $state(false);
  /** Active saved character ID when `flow === "character"`. */
  targetCharacterId = $state<string | null>(null);
  /** Per-character direct edit conversations (capped and stored locally). */
  characterSessions = $state<Record<string, SessionTurn[]>>(loadCharacterChatSessions());
  /** How many oldest turns were omitted for a given character's last request. */
  characterDropped = $state<Record<string, number>>({});
  /** The newest failure, shown at the end of its flow's conversation. */
  error = $state<{ flow: EnhanceFlow; text: string; recovery?: OpenRouterRecoveryKind | null } | null>(null);
  /** Per-answer extras, by the answer's session timestamp. */
  meta = $state<Record<number, ChatAnswerMeta>>({});
  pending = $state<NaiEnhancePending | null>(null);
  memoryReview = $state<{ at: number; flow: EnhanceFlow; items: PendingLearnedFact[] } | null>(null);
  recipeDraftSeed = $state<{ exchanges: { user: string; reply: string; prompt: string }[] } | null>(null);
  editingRecipeId = $state<string | null>(null);
  showUndo = $state(false);
  /** Which flow the undo pill belongs to, for its label. */
  undoFlow = $state<EnhanceFlow>("nai");
  /** Images attached to the message being typed, in the order the model will see them. */
  references = $state<NaiEnhanceReference[]>([]);
  /**
   * V5 only: answers are written for V5 Full, and applying one also switches to
   * V5 Full with the Curated-leaning settings in `NOVELAI_CURATE`. Off each
   * time the window opens, so it only happens when ticked.
   */
  curate = $state(false);
  /**
   * V5 only: which side wins when a saved canon character's card disagrees
   * with canon. Back to saved each time the window opens; an answer that lists
   * differences offers the switch as a redo.
   */
  canonPriority = $state<NaiCanonPriority>("saved");
  /**
   * Whether saved characters' memory notes go out with the request. On each
   * time the window opens; unticked, a request works from the text and saved
   * looks alone, the clean start for a composition that keeps failing.
   */
  useMemory = $state(true);
  /** General only, not saved: how long a prompt to write, and whether to add artist tags. */
  length = $state<EnhanceLength>("medium");
  includeArtists = $state(false);
  /**
   * V5 only: opt-in toggle to generate neutral white-background shots per
   * character on Apply and stitch them left-to-right into one Character PR
   * when an Enhance answer produces 2 or more characters.
   */
  stitchPr = $state(false);

  private openTabIds = new Set<string>();
  private parked = new Map<string, ParkedTabChat>();
  private lastAppliedFingerprint: LiveAppliedFingerprints = emptyAppliedFingerprints();
  private snapshot: UndoSnapshot | null = null;
  private undoTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * The request in flight, if any. Stop and New chat abort it, which stops it
   * on the backend as well, so the next message starts at once.
   */
  private request: AbortController | null = null;

  get busy(): boolean {
    return this.busyFlow !== null;
  }

  private livePromptSnapshot(): LivePromptSnapshot {
    const boxes = generation.novelaiSettings.characters.filter((c) => c.enabled !== false);
    return {
      base: generation.positivePrompt ?? "",
      uc: generation.negativePrompt ?? "",
      characters: boxes.map((c) => c.prompt ?? ""),
      characterUcs: boxes.map((c) => c.negative_prompt ?? ""),
    };
  }

  /** True when the live generation prompt boxes for `flow` hold any text. */
  hasLivePrompt(flow: EnhanceFlow = this.flow): boolean {
    return hasLivePromptContent(flow, this.livePromptSnapshot());
  }

  private getOrCreateParked(tabId: string): ParkedTabChat {
    return (
      this.parked.get(tabId) ?? {
        input: "",
        references: [],
        includeExisting: false,
        stitchPr: false,
        lastAppliedFingerprint: emptyAppliedFingerprints(),
        error: null,
        meta: {},
      }
    );
  }

  /**
   * Follow the generation tabs: park the outgoing tab's draft, errors and
   * answer metadata, restore the incoming tab's, and forget closed tabs.
   */
  syncTabs(activeId: string, openIds: string[]): void {
    this.openTabIds = new Set(openIds);
    if (this.activeTabId !== null && this.activeTabId !== activeId) {
      this.parked.set(this.activeTabId, {
        input: this.input,
        references: this.references,
        includeExisting: this.includeExisting,
        stitchPr: this.stitchPr,
        lastAppliedFingerprint: { ...this.lastAppliedFingerprint },
        error: this.error,
        meta: this.meta,
      });
      const restored = this.parked.get(activeId);
      this.input = restored?.input ?? "";
      this.references = restored?.references ?? [];
      this.includeExisting = restored?.includeExisting ?? false;
      this.stitchPr = restored?.stitchPr ?? false;
      this.lastAppliedFingerprint = restored
        ? { ...restored.lastAppliedFingerprint }
        : emptyAppliedFingerprints();
      this.error = restored?.error ?? null;
      this.meta = restored?.meta ?? {};
      this.view = "chat";
      this.pending = null;
      this.memoryReview = null;
      this.recipeDraftSeed = null;
      this.editingRecipeId = null;
      this.curate = false;
      this.canonPriority = "saved";
      this.useMemory = true;
      this.clearUndo();
      if (this.open && this.flow !== "character") this.flow = currentEnhanceFlow();
    }
    this.activeTabId = activeId;
    this.parked.delete(activeId);
    for (const id of this.parked.keys()) {
      if (!this.openTabIds.has(id)) this.parked.delete(id);
    }
    if (this.sending?.tabId && !this.openTabIds.has(this.sending.tabId)) {
      this.cancelRequest();
    }
    if (novelai.stitchPrJob?.tabId && !this.openTabIds.has(novelai.stitchPrJob.tabId)) {
      cancelActiveStitchPr();
    }
  }

  /** Open the chat window on a flow's conversation. */
  openChat(flow: EnhanceFlow = currentEnhanceFlow()): void {
    if (!this.open) {
      this.curate = false;
      this.canonPriority = "saved";
      this.useMemory = true;
    }
    if (flow !== "character") {
      const currentFp = livePromptFingerprint(flow, this.livePromptSnapshot());
      if (currentFp === "") {
        this.includeExisting = false;
        this.lastAppliedFingerprint[flow] = null;
      } else if (shouldAutoIncludeCurrent(this.lastAppliedFingerprint[flow], currentFp)) {
        this.includeExisting = true;
        this.lastAppliedFingerprint[flow] = currentFp;
      }
    }
    this.flow = flow;
    this.view = "chat";
    this.open = true;
    novelai.hydrateStitchCache();
  }

  /** Close the window. The conversation stays, and an answer on its way still lands in it. */
  close(): void {
    this.open = false;
    this.view = "chat";
    this.pending = null;
    this.memoryReview = null;
    this.recipeDraftSeed = null;
    this.editingRecipeId = null;
  }

  backToChat(): void {
    this.view = "chat";
    this.pending = null;
    this.memoryReview = null;
    this.recipeDraftSeed = null;
    this.editingRecipeId = null;
  }

  openRecipes(): void {
    this.pending = null;
    this.memoryReview = null;
    this.recipeDraftSeed = null;
    this.editingRecipeId = null;
    this.view = "recipes";
  }

  /** Open the Enhance modal directly on the Recipes tab from the Generate page. */
  openRecipesWindow(): void {
    this.flow = currentEnhanceFlow();
    this.pending = null;
    this.memoryReview = null;
    this.recipeDraftSeed = null;
    this.editingRecipeId = null;
    this.view = "recipes";
    this.open = true;
  }

  openSaveRecipeFromChat(exchanges: { user: string; reply: string; prompt: string }[]): void {
    this.pending = null;
    this.memoryReview = null;
    this.editingRecipeId = null;
    this.recipeDraftSeed = { exchanges: exchanges.slice(-6) };
    this.view = "recipes";
  }

  openEditRecipe(id: string): void {
    this.pending = null;
    this.memoryReview = null;
    this.recipeDraftSeed = null;
    this.editingRecipeId = id;
    this.view = "recipes";
  }

  clearRecipeDraftSeed(): void {
    this.recipeDraftSeed = null;
  }

  clearEditingRecipeId(): void {
    this.editingRecipeId = null;
  }

  /** Open the chat window directly on a saved character's edit conversation. */
  openCharacterChat(characterId?: string): void {
    const resolvedId =
      (characterId && savedCharacters.characters.find((c) => c.id === characterId)?.id) ||
      (this.targetCharacterId &&
        savedCharacters.characters.find((c) => c.id === this.targetCharacterId)?.id) ||
      savedCharacters.currentCharacters[0]?.id ||
      savedCharacters.characters[0]?.id ||
      null;
    if (!this.open) this.useMemory = true;
    this.targetCharacterId = resolvedId;
    this.flow = "character";
    this.view = "chat";
    this.pending = null;
    this.memoryReview = null;
    this.recipeDraftSeed = null;
    this.editingRecipeId = null;
    if (this.error?.flow === "character") this.error = null;
    this.open = true;
  }

  /** Switch the character targeted by direct character chat. */
  selectTargetCharacter(characterId: string): void {
    if (this.targetCharacterId === characterId) return;
    this.targetCharacterId = characterId;
    if (this.error?.flow === "character") this.error = null;
  }

  characterTurns(characterId: string | null = this.targetCharacterId): SessionTurn[] {
    return characterId ? (this.characterSessions[characterId] ?? []) : [];
  }

  droppedCount(flow: EnhanceFlow): number {
    if (flow === "character") {
      return this.targetCharacterId ? (this.characterDropped[this.targetCharacterId] ?? 0) : 0;
    }
    return enhancerSessions.dropped[sessionFlowOf(flow)];
  }

  noteCharacterDropped(characterId: string, count: number): void {
    if (this.characterDropped[characterId] !== count) {
      this.characterDropped = { ...this.characterDropped, [characterId]: count };
    }
  }

  /**
   * Mark a request as started and hand back the signal its calls should carry.
   * Any request still running is cancelled first: only one answer can land.
   */
  beginRequest(
    flow: EnhanceFlow,
    text: string,
    references: NaiEnhanceReference[],
    tabId: string | null = this.activeTabId,
    characterId: string | null = flow === "character" ? this.targetCharacterId : null,
    restoreInput?: string,
    restoreIncludeExisting?: boolean,
  ): AbortSignal {
    this.cancelRequest();
    this.request = new AbortController();
    this.busyFlow = flow;
    this.sending = { flow, tabId, characterId, text, references, restoreInput, restoreIncludeExisting };
    if (tabId && this.activeTabId && tabId !== this.activeTabId) {
      const entry = this.parked.get(tabId);
      if (entry?.error?.flow === flow) this.parked.set(tabId, { ...entry, error: null });
    } else if (this.error?.flow === flow) {
      this.error = null;
    }
    return this.request.signal;
  }

  /**
   * Mark the request that owns `signal` as done. A cancelled one is ignored:
   * cancelling already cleared the state, and a newer request may own it now.
   */
  endRequest(signal: AbortSignal): void {
    if (this.request?.signal !== signal) return;
    this.request = null;
    this.busyFlow = null;
    this.sending = null;
  }

  /** Stop the answer on its way. What was sent goes back into the box. */
  stop(): void {
    const sent = this.sending;
    this.cancelRequest();
    if (
      sent &&
      sent.tabId === this.activeTabId &&
      sent.flow === this.flow &&
      !this.input.trim() &&
      this.references.length === 0
    ) {
      this.input = sent.restoreInput ?? sent.text;
      this.references = sent.references;
      if (sent.restoreIncludeExisting) this.includeExisting = true;
    }
  }

  private cancelRequest(): void {
    this.request?.abort();
    this.request = null;
    this.busyFlow = null;
    this.sending = null;
  }

  /**
   * Add a finished exchange to its flow's conversation. Returns its timestamp,
   * or null when the session refused it (an empty side).
   */
  addAnswer(
    flow: EnhanceFlow,
    user: string,
    assistant: string,
    meta: ChatAnswerMeta,
    tabId: string | null = this.activeTabId,
  ): number | null {
    if (flow === "character") {
      if (!user.trim() || !assistant.trim()) return null;
      const cid = meta.characterTargetId ?? this.targetCharacterId;
      if (!cid) return null;
      const existing = this.characterSessions[cid] ?? [];
      const last = existing[existing.length - 1];
      const at = Math.max(Date.now(), (last?.at ?? 0) + 1);
      const updated = [...existing, { user, assistant, at }].slice(-MAX_CHARACTER_CHAT_TURNS);
      const next: Record<string, SessionTurn[]> = {};
      for (const [key, turns] of Object.entries(this.characterSessions)) {
        if (key !== cid) next[key] = turns;
      }
      next[cid] = updated;
      const keys = Object.keys(next);
      if (keys.length > MAX_CHARACTER_CHATS) {
        for (const oldKey of keys.slice(0, keys.length - MAX_CHARACTER_CHATS)) {
          delete next[oldKey];
        }
      }
      this.characterSessions = next;
      saveCharacterChatSessions(next);
      this.meta = { ...this.meta, [at]: meta };
      return at;
    }
    const isParked = !!tabId && !!this.activeTabId && tabId !== this.activeTabId;
    if (isParked && !this.openTabIds.has(tabId)) return null;
    const at = enhancerSessions.record(sessionFlowOf(flow), user, assistant, tabId ?? undefined);
    if (at === null) return null;
    if (isParked) {
      const entry = this.getOrCreateParked(tabId);
      entry.meta = { ...entry.meta, [at]: meta };
      this.parked.set(tabId, entry);
      return at;
    }
    this.meta = { ...this.meta, [at]: meta };
    return at;
  }

  /** Show a failure at the end of the conversation, and give the user their message back. */
  fail(
    flow: EnhanceFlow,
    text: string,
    request: ChatRequest,
    tabId: string | null = this.activeTabId,
    recovery: OpenRouterRecoveryKind | null = null,
  ): void {
    if (tabId && this.activeTabId && tabId !== this.activeTabId) {
      if (!this.openTabIds.has(tabId)) return;
      const entry = this.getOrCreateParked(tabId);
      entry.error = { flow, text, recovery };
      if (!entry.input.trim() && entry.references.length === 0) {
        entry.input = request.text;
        entry.references = request.references;
        if (request.includeExisting) entry.includeExisting = true;
      }
      this.parked.set(tabId, entry);
      return;
    }
    this.error = { flow, text, recovery };
    if (flow === this.flow && !this.input.trim() && this.references.length === 0) {
      this.input = request.text;
      this.references = request.references;
      if (request.includeExisting) this.includeExisting = true;
    }
  }

  dismissError(): void {
    this.error = null;
  }

  /** A flow's conversation, oldest first. */
  exchanges(flow: EnhanceFlow): ChatExchange[] {
    const turns =
      flow === "character"
        ? this.characterTurns(this.targetCharacterId)
        : enhancerSessions.turns(sessionFlowOf(flow));
    return turns.map((t) => {
      const { reply, prompt } = splitReply(t.assistant);
      return { at: t.at, user: t.user, reply, prompt, meta: this.meta[t.at] };
    });
  }

  /** Take back a flow's newest exchange, so it can be asked again. */
  takeBackLast(flow: EnhanceFlow): void {
    if (flow === "character") {
      const cid = this.targetCharacterId;
      if (!cid) return;
      const turns = this.characterSessions[cid] ?? [];
      const last = turns[turns.length - 1];
      if (!last) return;
      const restTurns = turns.slice(0, -1);
      const next = { ...this.characterSessions };
      if (restTurns.length > 0) next[cid] = restTurns;
      else delete next[cid];
      this.characterSessions = next;
      saveCharacterChatSessions(next);
      const { [last.at]: _, ...rest } = this.meta;
      this.meta = rest;
      return;
    }
    const turns = enhancerSessions.turns(sessionFlowOf(flow));
    const last = turns[turns.length - 1];
    if (!last) return;
    enhancerSessions.dropLast(sessionFlowOf(flow));
    const { [last.at]: _, ...rest } = this.meta;
    this.meta = rest;
  }

  /** Start the flow's conversation over, stopping an answer still on its way. */
  newChat(flow: EnhanceFlow): void {
    if (flow === "character") {
      if (
        this.busyFlow === "character" &&
        (!this.sending?.characterId || this.sending.characterId === this.targetCharacterId)
      ) {
        this.cancelRequest();
      }
      const cid = this.targetCharacterId;
      if (cid) {
        const gone = new Set((this.characterSessions[cid] ?? []).map((t) => t.at));
        const next = { ...this.characterSessions };
        delete next[cid];
        this.characterSessions = next;
        saveCharacterChatSessions(next);
        this.characterDropped = { ...this.characterDropped, [cid]: 0 };
        this.meta = Object.fromEntries(Object.entries(this.meta).filter(([at]) => !gone.has(Number(at))));
      }
      if (this.error?.flow === "character") this.error = null;
      return;
    }
    if (this.busyFlow === flow && (!this.sending?.tabId || this.sending.tabId === this.activeTabId)) {
      this.cancelRequest();
    }
    const gone = new Set(enhancerSessions.turns(sessionFlowOf(flow)).map((t) => t.at));
    enhancerSessions.clear(sessionFlowOf(flow));
    this.meta = Object.fromEntries(Object.entries(this.meta).filter(([at]) => !gone.has(Number(at))));
    this.lastAppliedFingerprint[flow] = null;
    this.includeExisting = false;
    if (flow === "nai") this.stitchPr = false;
    if (this.error?.flow === flow) this.error = null;
    if (this.view === "review" || this.view === "memory") this.backToChat();
  }

  /** Apply a direct character-chat proposal onto the live saved character card (with Undo). */
  applyCharacterUpdate(at: number, targetId?: string): boolean {
    const cid = targetId ?? this.meta[at]?.characterTargetId ?? this.targetCharacterId;
    if (!cid) return false;
    const card = savedCharacters.characters.find((c) => c.id === cid);
    const turn = this.characterTurns(cid).find((t) => t.at === at);
    if (!card || !turn) return false;
    const { proposal } = parseCharacterChatResponse(turn.assistant, card.name, card.negative);
    if (!proposal?.prompt.trim()) return false;
    const prev = { name: card.name, prompt: card.prompt, negative: card.negative };
    const nextName = proposal.name.trim();
    savedCharacters.update(card.id, {
      ...(nextName ? { name: nextName } : {}),
      prompt: proposal.prompt,
      negative: proposal.negative,
    });
    this.markApplied(at);
    this.meta = {
      ...this.meta,
      [at]: { ...(this.meta[at] ?? {}), applied: true, characterApplied: "updated" },
    };
    gallery.showToast(
      locale.t("characters.chat.toast_updated", { name: nextName || card.name }),
      "success",
      {
        actionLabel: locale.t("characters.undo"),
        onAction: () => savedCharacters.update(card.id, prev),
        durationMs: 8000,
      },
    );
    return true;
  }

  /** Save a direct character-chat proposal as a variant under the target card. */
  applyCharacterAsVariant(at: number, variantName: string, targetId?: string): boolean {
    const cid = targetId ?? this.meta[at]?.characterTargetId ?? this.targetCharacterId;
    if (!cid) return false;
    const card = savedCharacters.characters.find((c) => c.id === cid);
    const turn = this.characterTurns(cid).find((t) => t.at === at);
    if (!card || !turn) return false;
    const { proposal } = parseCharacterChatResponse(turn.assistant, card.name, card.negative);
    if (!proposal?.prompt.trim()) return false;
    const parentId = card.parentId ?? card.id;
    const parentCard = savedCharacters.characters.find((c) => c.id === parentId) ?? card;
    const cleanName =
      variantName.trim() ||
      `${parentCard.name} (${proposal.variant || locale.t("characters.dupes.variant_default")})`;
    savedCharacters.saveExtracted(
      [
        {
          name: cleanName,
          prompt: proposal.prompt,
          negative: proposal.negative,
          parentId,
        },
      ],
      card.architecture,
    );
    this.markApplied(at);
    this.meta = {
      ...this.meta,
      [at]: { ...(this.meta[at] ?? {}), applied: true, characterApplied: "variant" },
    };
    gallery.showToast(locale.t("characters.chat.toast_variant_saved", { name: cleanName }), "success");
    return true;
  }

  /** Save or dismiss inline learned-memory suggestions right from a chat answer card. */
  resolveInlineMemory(at: number, save: boolean): void {
    const m = this.meta[at];
    if (!m?.pendingMemory?.length) return;
    const kept = save ? m.pendingMemory.filter((item) => item.keep && item.fact.trim()) : [];
    const onSave = m.onSaveMemory;
    this.meta = {
      ...this.meta,
      [at]: { ...m, pendingMemory: undefined, onSaveMemory: undefined },
    };
    if (save && kept.length > 0) onSave?.(kept);
  }

  private openMemoryReview(at: number, flow: EnhanceFlow): boolean {
    const m = this.meta[at];
    if (!m?.pendingMemory?.length) return false;
    this.pending = null;
    this.memoryReview = {
      at,
      flow,
      items: m.pendingMemory.map((item) => ({ ...item })),
    };
    this.view = "memory";
    return true;
  }

  /** Complete the bundled-model memory review step after applying an answer. */
  finishMemoryReview(save: boolean): void {
    const rev = this.memoryReview;
    if (!rev) return;
    const m = this.meta[rev.at];
    const kept = save ? rev.items.filter((item) => item.keep && item.fact.trim()) : [];
    const onSave = m?.onSaveMemory;
    if (m) {
      this.meta = {
        ...this.meta,
        [rev.at]: { ...m, pendingMemory: undefined, onSaveMemory: undefined },
      };
    }
    this.memoryReview = null;
    if (save && kept.length > 0) onSave?.(kept);
    this.finishApply(rev.flow);
  }

  private markApplied(at: number | undefined): void {
    if (at === undefined) return;
    const m = this.meta[at] ?? {};
    const onApplied = m.onApplied;
    this.meta = { ...this.meta, [at]: { ...m, applied: true, onApplied: undefined } };
    // Memory is saved once, by the first apply.
    onApplied?.();
  }

  get canAddReference(): boolean {
    return this.references.length < NAI_MAX_REFERENCES;
  }

  /** How many more images will fit, for the gallery picker's own cap. */
  get referenceSlotsLeft(): number {
    return Math.max(0, NAI_MAX_REFERENCES - this.references.length);
  }

  /**
   * Attach images, silently dropping any past the cap.
   *
   * Takes a list because two of the three sources hand over more than one at a
   * time: a multi-select file picker and the gallery picker. Dropping the tail
   * rather than refusing the batch keeps a five-image drop from being a no-op.
   */
  addReferences(base64: string[]): void {
    const room = this.referenceSlotsLeft;
    if (room <= 0) return;
    const added = base64
      .filter((b) => b.trim() !== "")
      .slice(0, room)
      .map((b) => ({ id: `ref-${++referenceSeq}`, base64: b, label: "" }));
    if (added.length === 0) return;
    this.references = [...this.references, ...added];
  }

  removeReference(id: string): void {
    this.references = this.references.filter((r) => r.id !== id);
  }

  setReferenceLabel(id: string, label: string): void {
    this.references = this.references.map((r) => (r.id === id ? { ...r, label } : r));
  }

  /** Paste the prompt box into the message, for the "tidy up what I have" case. */
  copyExistingPrompt(): void {
    this.input = generation.positivePrompt ?? "";
  }

  /** Live saved characters matched on `at` that have `usePreciseReference` enabled and an image. */
  matchedPreciseRefCards(at: number): SavedCharacter[] {
    const ids = this.meta[at]?.matchedCharacterIds;
    if (!ids?.length) return [];
    const byId = new Map(savedCharacters.characters.map((c) => [c.id, c]));
    return ids
      .map((id) => byId.get(id))
      .filter(
        (c): c is SavedCharacter =>
          Boolean(
            c &&
              c.usePreciseReference &&
              effectiveCharacterPreciseReferences(c).length > 0,
          ),
      );
  }

  /** Toggle whether answer `at` should attach `characterId`'s Precise References on apply. */
  toggleAnswerCharacterRef(at: number, characterId: string): void {
    const m = this.meta[at] ?? {};
    const disabled = new Set(m.disabledCharacterRefIds ?? []);
    if (disabled.has(characterId)) disabled.delete(characterId);
    else disabled.add(characterId);
    this.meta = {
      ...this.meta,
      [at]: { ...m, disabledCharacterRefIds: [...disabled] },
    };
    if (this.pending?.answerAt === at) {
      this.pending = {
        ...this.pending,
        selectedCharacterRefIds: this.pending.characterRefIds.filter((id) => !disabled.has(id)),
      };
    }
  }

  /** Toggle whether the active V5 review should attach character PRs on apply. */
  togglePendingCharacterRef(characterId: string): void {
    const p = this.pending;
    if (!p || !p.characterRefIds.includes(characterId)) return;
    const selected = p.selectedCharacterRefIds.includes(characterId)
      ? p.selectedCharacterRefIds.filter((id) => id !== characterId)
      : [...p.selectedCharacterRefIds, characterId];
    this.pending = { ...p, selectedCharacterRefIds: selected };
    if (p.answerAt !== undefined) {
      const m = this.meta[p.answerAt] ?? {};
      const selectedSet = new Set(selected);
      this.meta = {
        ...this.meta,
        [p.answerAt]: {
          ...m,
          disabledCharacterRefIds: p.characterRefIds.filter((id) => !selectedSet.has(id)),
        },
      };
    }
  }

  private resolveStitchPlan(opts: {
    boxes: readonly string[];
    basePrompt?: string;
    explicitIds?: readonly (string | null)[];
    explicitCanonFlags?: readonly (boolean | null | undefined)[];
    canonDiffs?: readonly string[];
    savedNames?: readonly (string | null)[];
    requestText?: string;
    disabledGuideIds?: readonly string[];
    centers?: readonly ({ x: number; y: number } | undefined)[];
    useCoords?: boolean;
    displayBoxNumbers?: readonly number[];
  }): StitchPlanPreview {
    if (opts.boxes.length < 2) {
      return { slots: [], allDirectCanon: false, cacheKey: null, cachedHit: false };
    }
    const allById = new Map(savedCharacters.characters.map((c) => [c.id, c]));
    const explicitCards: (SavedCharacter | null)[] = opts.boxes.map((_, i) => {
      const cid = opts.explicitIds?.[i] ?? null;
      return cid ? (allById.get(cid) ?? null) : null;
    });
    const claimedIds = new Set(
      explicitCards.filter((c): c is SavedCharacter => c !== null).map((c) => c.id),
    );
    const unresolvedIndices: number[] = [];
    const unresolvedPrompts: string[] = [];
    const unresolvedNames: (string | null)[] = [];
    for (let i = 0; i < opts.boxes.length; i++) {
      if (explicitCards[i]) continue;
      unresolvedIndices.push(i);
      unresolvedPrompts.push(opts.boxes[i] ?? "");
      unresolvedNames.push(opts.savedNames?.[i] ?? null);
    }
    const fallbackPool = savedCharacters.currentCharacters.filter((c) => !claimedIds.has(c.id));
    const fallbackResolved =
      unresolvedPrompts.length > 0
        ? resolveEnhanceBoxCharacters(
            unresolvedPrompts,
            unresolvedNames,
            fallbackPool,
            opts.requestText ? [opts.requestText] : [],
            (n) => locale.t("prompt_assistant.nai_field_character", { index: String(n) }),
          )
        : [];
    const cardsBySlot: (SavedCharacter | null)[] = [...explicitCards];
    unresolvedIndices.forEach((origIdx, k) => {
      const cid = fallbackResolved[k]?.characterId ?? null;
      cardsBySlot[origIdx] = cid ? (allById.get(cid) ?? null) : null;
    });

    const disabledSet = new Set(opts.disabledGuideIds ?? []);
    const order = computeLeftToRightOrder(
      opts.boxes.map((prompt, i) => ({ prompt, center: opts.centers?.[i] })),
      Boolean(opts.useCoords),
    );
    const charTagSet = autocomplete.characterTagSet;
    const copyrightTagSet = autocomplete.copyrightTagSet;

    const slots: StitchSlotPreview[] = order.map((origIdx) => {
      const card = cardsBySlot[origIdx] ?? null;
      const boxPrompt = opts.boxes[origIdx] ?? "";
      const boxNumber = opts.displayBoxNumbers?.[origIdx] ?? origIdx + 1;
      const guideRefCount = card ? effectiveCharacterPreciseReferences(card).length : 0;
      const hasCardPr = guideRefCount > 0;
      const stitchSource = card ? resolveCharacterStitchSource(card) : null;
      const { isDirectCanon, canonTag } = classifyStitchSlotCanon({
        boxPrompt,
        basePrompt: opts.basePrompt,
        card,
        explicitCanon: opts.explicitCanonFlags?.[origIdx] ?? null,
        canonDiffs: opts.canonDiffs,
        knownCharacterTags: charTagSet,
        knownCopyrightTags: copyrightTagSet,
      });
      const reusesImage = Boolean(stitchSource);
      return {
        boxIndex: origIdx,
        characterId: card?.id ?? null,
        label:
          card?.name.trim() ||
          locale.t("prompt_assistant.nai_field_character", { index: String(boxNumber) }),
        card,
        hasCardPr,
        guideEnabled: !reusesImage && !isDirectCanon && hasCardPr && !disabledSet.has(card!.id),
        guideRefCount,
        isDirectCanon,
        canonTag,
        stitchSource,
        reusesImage,
      };
    });

    const allDirectCanon = isAllDirectCanonCast(slots);
    let cacheKey: string | null = null;
    let cachedHit = false;
    if (!allDirectCanon && slots.length >= 2) {
      const canvasMode = generation.novelAiModel?.preciseReferenceFidelity ? "letterbox" : "bucket";
      cacheKey = buildStitchCacheKey(
        slots.map((s) => ({
          cardId: s.card?.id ?? null,
          stitchSourceFingerprint: s.stitchSource?.fingerprint ?? null,
          isDirectCanon: s.isDirectCanon,
          canonTag: s.canonTag,
          boxPrompt: opts.boxes[s.boxIndex] ?? "",
          cardPrompt: s.card?.prompt ?? null,
          guideEnabled: s.guideEnabled,
          guideFingerprint:
            s.card && s.guideEnabled
              ? `g:${fnv1a64Hex(
                  effectiveCharacterPreciseReferences(s.card)
                    .map((r) => r.reference || r.thumbnail)
                    .join("|"),
                )}`
              : null,
        })),
        canvasMode,
      );
      cachedHit = Boolean(novelai.getCachedStitch(cacheKey));
    }

    return { slots, allDirectCanon, cacheKey, cachedHit };
  }

  /** Ordered Stitch PR cast plan for a 2+ character V5 answer. */
  answerStitchPlan(at: number): StitchPlanPreview {
    const parsed = this.naiFields(at);
    if (!parsed || parsed.characters.length < 2) {
      return { slots: [], allDirectCanon: false, cacheKey: null, cachedHit: false };
    }
    const m = this.meta[at];
    const boxes = parsed.characters;
    const explicitIds =
      m?.boxCharacterIds && m.boxCharacterIds.length === boxes.length
        ? m.boxCharacterIds
        : undefined;
    const explicitCanonFlags =
      m?.boxCharacterCanon && m.boxCharacterCanon.length === boxes.length
        ? m.boxCharacterCanon
        : parsed.characterCanonFlags;
    return this.resolveStitchPlan({
      boxes,
      basePrompt: parsed.base,
      explicitIds,
      explicitCanonFlags,
      canonDiffs: parsed.canon,
      savedNames: parsed.characterSavedNames,
      requestText: m?.request?.text,
      disabledGuideIds: m?.disabledStitchGuideIds,
    });
  }

  /** Ordered left-to-right cast preview for Stitch PR on a 2+ character V5 answer. */
  answerStitchSlots(at: number): StitchSlotPreview[] {
    return this.answerStitchPlan(at).slots;
  }

  /** Ordered Stitch PR cast plan inside the active V5 review. */
  pendingStitchPlan(): StitchPlanPreview {
    const p = this.pending;
    if (!p) {
      return { slots: [], allDirectCanon: false, cacheKey: null, cachedHit: false };
    }
    const live = p.characters.filter((c) => !c.removes && c.selected && c.after.trim() !== "");
    if (live.length < 2) {
      return { slots: [], allDirectCanon: false, cacheKey: null, cachedHit: false };
    }
    const existingChars = generation.novelaiSettings.characters;
    return this.resolveStitchPlan({
      boxes: live.map((r) => r.after),
      basePrompt: p.base.selected ? p.base.after : p.base.before,
      explicitIds: live.map((r) => r.sourceCharacterId),
      explicitCanonFlags: live.map((r) => r.canonCharacter),
      canonDiffs: p.canon,
      disabledGuideIds: p.disabledStitchGuideIds,
      centers: live.map((r) =>
        r.targetIndex !== null ? existingChars[r.targetIndex]?.center : undefined,
      ),
      useCoords: generation.novelaiSettings.use_coords,
      displayBoxNumbers: live.map((r, i) => (r.targetIndex ?? i) + 1),
    });
  }

  /** Ordered left-to-right cast preview for Stitch PR inside the active V5 review. */
  pendingStitchSlots(): StitchSlotPreview[] {
    return this.pendingStitchPlan().slots;
  }

  /** Toggle Stitch PR on V5 chat answer `at` (and sync active review if matching). */
  toggleAnswerStitchPr(at: number): void {
    const m = this.meta[at] ?? {};
    const next = !m.stitchPr;
    this.meta = {
      ...this.meta,
      [at]: { ...m, stitchPr: next },
    };
    if (this.pending?.answerAt === at) {
      this.pending = { ...this.pending, stitchPr: next };
    }
  }

  /** Toggle Stitch PR inside the active V5 review (and sync its source answer if present). */
  togglePendingStitchPr(): void {
    const p = this.pending;
    if (!p) return;
    const next = !p.stitchPr;
    this.pending = { ...p, stitchPr: next };
    if (p.answerAt !== undefined) {
      const m = this.meta[p.answerAt] ?? {};
      this.meta = {
        ...this.meta,
        [p.answerAt]: { ...m, stitchPr: next },
      };
    }
  }

  /** Toggle whether `characterId`'s own PR guides its neutral Stitch PR shot on answer `at`. */
  toggleAnswerStitchGuide(at: number, characterId: string): void {
    const m = this.meta[at] ?? {};
    const disabled = new Set(m.disabledStitchGuideIds ?? []);
    if (disabled.has(characterId)) disabled.delete(characterId);
    else disabled.add(characterId);
    const list = [...disabled];
    this.meta = {
      ...this.meta,
      [at]: { ...m, disabledStitchGuideIds: list },
    };
    if (this.pending?.answerAt === at) {
      this.pending = { ...this.pending, disabledStitchGuideIds: list };
    }
  }

  /** Toggle whether `characterId`'s own PR guides its neutral Stitch PR shot in active review. */
  togglePendingStitchGuide(characterId: string): void {
    const p = this.pending;
    if (!p) return;
    const disabled = new Set(p.disabledStitchGuideIds);
    if (disabled.has(characterId)) disabled.delete(characterId);
    else disabled.add(characterId);
    const list = [...disabled];
    this.pending = { ...p, disabledStitchGuideIds: list };
    if (p.answerAt !== undefined) {
      const m = this.meta[p.answerAt] ?? {};
      this.meta = {
        ...this.meta,
        [p.answerAt]: { ...m, disabledStitchGuideIds: list },
      };
    }
  }

  private buildKeepCharacterIds(
    at: number | undefined,
    attachCards: readonly SavedCharacter[],
    disabledIds: ReadonlySet<string>,
    untouchedBoxPrompts: readonly string[],
  ): Set<string> {
    const keepIds = new Set(attachCards.map((c) => c.id));
    const attachIdSet = new Set(keepIds);
    const byId = new Map(savedCharacters.characters.map((c) => [c.id, c]));

    const addMatchedId = (id: string) => {
      if (disabledIds.has(id)) return;
      keepIds.add(id);
      const card = byId.get(id);
      if (card?.parentId && !attachIdSet.has(id)) {
        keepIds.add(card.parentId);
      }
    };

    if (at !== undefined) {
      for (const id of this.meta[at]?.matchedCharacterIds ?? []) {
        addMatchedId(id);
      }
    }

    if (untouchedBoxPrompts.length > 0 && savedCharacters.currentCharacters.length > 0) {
      const hits = matchCharacterCardsInText(savedCharacters.currentCharacters, [], {
        base: "",
        characters: untouchedBoxPrompts,
      });
      for (const hit of hits) {
        addMatchedId(hit.id);
      }
    }

    return keepIds;
  }

  private async attachPendingCharacterRefs(
    cards: readonly SavedCharacter[],
    snap: UndoSnapshot,
    opts: {
      pruneStale: boolean;
      keepIds: ReadonlySet<string>;
      output?: { base: string; characters?: readonly string[] };
    },
  ): Promise<void> {
    let pruned: NovelAiDirectorReference[] = [];
    if (opts.pruneStale) {
      const hasUntaggedNonStyle = generation.novelaiSettings.director_references.some(
        (r) =>
          Boolean(r.image) &&
          !r.source_character_id &&
          novelAiReferenceBaseType(r.description) !== NAI_REF_STYLE,
      );
      if (hasUntaggedNonStyle && savedCharacters.characters.length > 0) {
        await reconcileUntaggedDirectorReferences(
          savedCharacters.characters,
          savedCharacters.currentArchitecture,
        );
        if (this.snapshot !== snap) return;
      }
      const slotCapacity = opts.output ? outputCharacterSlotCapacity(opts.output) : null;
      const pruneUnlinkedCharacterRefs =
        slotCapacity === 0 || (cards.length > 0 && slotCapacity !== null && slotCapacity <= cards.length);
      pruned = pruneUnrelatedAttachedCharacterReferences(opts.keepIds, {
        pruneUnlinkedCharacterRefs,
      });
      if (pruned.length > 0) {
        snap.removedCharacterRefs = [...(snap.removedCharacterRefs ?? []), ...pruned];
      }
    }

    if (cards.length === 0) {
      if (pruned.length > 0) {
        gallery.showToast(
          locale.t("characters.references.toast_removed_unrelated", {
            count: String(pruned.length),
          }),
          "info",
        );
      }
      return;
    }

    const res = await attachCharacterPreciseReferences(cards, {
      requireEnabled: true,
      forceReplaceVibes: false,
      autoAttached: true,
    });
    if (this.snapshot !== snap) {
      if (res.addedBase64s.length > 0) removeDirectorReferencesByImages(res.addedBase64s);
      if (pruned.length > 0) restoreDirectorReferences(pruned);
      return;
    }
    if (res.addedBase64s.length > 0) {
      snap.addedDirectorRefImages = [
        ...(snap.addedDirectorRefImages ?? []),
        ...res.addedBase64s,
      ];
      gallery.showToast(
        locale.t("characters.references.toast_attached_enhance", {
          count: String(res.addedBase64s.length),
          names: res.attachedNames.join(", "),
        }),
        "success",
      );
      return;
    }
    if (res.skippedVibes) {
      gallery.showToast(locale.t("characters.references.toast_vibes_active"), "info");
    } else if (res.skippedFull && res.replacedCount === 0) {
      gallery.showToast(
        locale.t("generation.novelai.reference.toast_full", {
          max: String(NOVELAI_MAX_DIRECTOR_REFERENCES),
        }),
        "info",
      );
    } else if (pruned.length > 0) {
      gallery.showToast(
        locale.t("characters.references.toast_removed_unrelated", {
          count: String(pruned.length),
        }),
        "info",
      );
    }
  }

  // ---- Applying an answer ------------------------------------------------

  /**
   * Write a general or H3 answer into the prompt box. `append` keeps the
   * current prompt and adds the answer after it, the way Compose did.
   */
  applyText(at: number, prompt: string, how: "replace" | "append"): void {
    if (!prompt.trim()) return;
    this.takeSnapshot();
    const snap = this.snapshot!;
    const current = generation.positivePrompt?.trim();
    generation.positivePrompt = how === "append" && current ? `${current}, ${prompt}` : prompt;
    generation.saveSettings();
    const flow: EnhanceFlow = this.flow === "h3" ? "h3" : "general";
    this.lastAppliedFingerprint[flow] = livePromptFingerprint(flow, this.livePromptSnapshot());
    this.includeExisting = false;
    if (flow === "general") {
      const appliedIds = new Set((this.meta[at]?.appliedRecipes ?? []).map((r) => r.id));
      const active = enhanceRecipes.activeRecipes;
      if (active.length > 0 && active.every((r) => appliedIds.has(r.id))) {
        enhanceRecipes.recordEnhancedFingerprint(
          recipePromptFingerprint(
            {
              positive: joinedUserPrompt(generation.positivePrompt, generation.extraPositiveBoxes),
              negative: joinedUserPrompt(generation.negativePrompt, generation.extraNegativeBoxes),
            },
            active,
          ),
        );
      }
      if (generation.isNovelAi && generation.supportsNovelAiPreciseReference && !this.meta[at]?.preserveActiveRefs) {
        const disabled = new Set(this.meta[at]?.disabledCharacterRefIds ?? []);
        const refCards = this.matchedPreciseRefCards(at).filter((c) => !disabled.has(c.id));
        if (refCards.length > 0 || how === "replace") {
          const keepIds = this.buildKeepCharacterIds(at, refCards, disabled, []);
          void this.attachPendingCharacterRefs(refCards, snap, {
            pruneStale: how === "replace",
            keepIds,
            output: { base: generation.positivePrompt ?? "" },
          });
        }
      }
    }
    this.markApplied(at);
    if (this.openMemoryReview(at, flow)) return;
    this.finishApply(flow);
  }

  /** A V5 answer's fields, read back from the conversation. */
  private naiFields(at: number): NaiParsedResponse | null {
    const ex = this.exchanges("nai").find((e) => e.at === at);
    if (!ex || !ex.prompt.trim()) return null;
    const parsed = parseNaiResponse(ex.prompt);
    return parsed.base.trim() ? parsed : null;
  }

  /**
   * The per-field review for a V5 answer, built against the boxes as they are
   * now. Every row starts ticked: the answer is one coherent prompt, and half
   * applying it leaves a base prompt describing characters that the boxes no
   * longer match.
   */
  private naiPending(at: number): NaiEnhancePending | null {
    const parsed = this.naiFields(at);
    const variant = naiV5Variant(generation.checkpoint);
    if (!parsed || !variant) return null;
    const m = this.meta[at];
    const boxes = generation.novelaiSettings.characters;
    const enabledBoxes = boxes
      .map((box, index) => ({ box, index }))
      .filter(({ box }) => box.enabled !== false);
    const disabled = new Set(m?.disabledCharacterRefIds ?? []);
    const refCards = this.matchedPreciseRefCards(at);
    const characterRefIds = refCards.map((c) => c.id);
    const selectedCharacterRefIds = characterRefIds.filter((id) => !disabled.has(id));
    const boxCharacterIds =
      m?.boxCharacterIds && m.boxCharacterIds.length === parsed.characters.length
        ? m.boxCharacterIds
        : resolveEnhanceBoxCharacters(
            parsed.characters,
            parsed.characterSavedNames ?? [],
            savedCharacters.currentCharacters,
            m?.request?.text ? [m.request.text] : [],
            (n) => locale.t("prompt_assistant.nai_field_character", { index: String(n) }),
          ).map((r) => r.characterId);
    return {
      variant,
      language: m?.language ?? resolveNaiLanguage(generation.naiEnhanceLanguage, parsed.base),
      budget: NAI_VARIANT_BUDGET[m?.curate ? "full" : variant],
      note: m?.note ?? "",
      problems: m?.problems ?? [],
      canon: m?.canon ?? [],
      characterRefIds,
      selectedCharacterRefIds,
      answerAt: at,
      onApplied: undefined,
      preserveActiveRefs: m?.preserveActiveRefs,
      stitchPr: Boolean(m?.stitchPr && parsed.characters.length >= 2),
      disabledStitchGuideIds: [...(m?.disabledStitchGuideIds ?? [])],
      base: { before: generation.positivePrompt, after: parsed.base, selected: true },
      uc: { before: generation.negativePrompt, after: parsed.uc, selected: true },
      characters: [
        ...parsed.characters.map((after, i) => {
          const target = enabledBoxes[i];
          return {
            before: target?.box.prompt ?? "",
            after,
            selected: true,
            targetIndex: target ? target.index : null,
            removes: false,
            ucBefore: target?.box.negative_prompt ?? "",
            ucAfter:
              parsed.characterUcs[i] ??
              (m?.clearMissingCharacterUcs ? "" : (target?.box.negative_prompt ?? "")),
            sourceCharacterId: boxCharacterIds[i] ?? null,
            canonCharacter: m?.boxCharacterCanon?.[i] ?? parsed.characterCanonFlags?.[i] ?? null,
          };
        }),
        // Boxes the answer came back short of. The base prompt it wrote
        // describes the cast it returned, so a box left standing puts a
        // character in the image that nothing asked for. Offered as a ticked
        // removal row rather than cleared behind the user's back, and only
        // for enabled boxes with something in them.
        ...enabledBoxes
          .slice(parsed.characters.length)
          .filter(({ box }) => (box.prompt ?? "").trim() !== "")
          .map(({ box, index }) => ({
            before: box.prompt ?? "",
            after: "",
            selected: true,
            targetIndex: index,
            removes: true,
            ucBefore: box.negative_prompt ?? "",
            ucAfter: "",
            sourceCharacterId: null,
          })),
      ],
    };
  }

  /** Open a V5 answer's per-field review. False when it has no fields or the model is not V5. */
  reviewAnswer(at: number): boolean {
    const p = this.naiPending(at);
    if (!p) return false;
    this.curate = !!this.meta[at]?.curate;
    this.pending = p;
    this.view = "review";
    return true;
  }

  /** Apply every field of a V5 answer, as the review would with nothing unticked. */
  applyAnswer(at: number): boolean {
    const p = this.naiPending(at);
    if (!p) return false;
    this.curate = !!this.meta[at]?.curate;
    this.pending = p;
    this.apply();
    return true;
  }

  // ---- The V5 review ------------------------------------------------------

  /** True once at least one row is ticked, which is what enables Apply. */
  get hasSelection(): boolean {
    const p = this.pending;
    if (!p) return false;
    return p.base.selected || p.uc.selected || p.characters.some((c) => c.selected);
  }

  /**
   * Every field that would be sent if the user applied right now.
   *
   * Concatenated the way NovelAI counts it, so the review's bar reflects the
   * selection rather than the whole answer. Unticked rows keep their current
   * text, because that is what will still be there afterwards.
   */
  get selectedText(): string {
    const p = this.pending;
    if (!p) return "";
    const parts = [
      p.base.selected ? p.base.after : p.base.before,
      p.uc.selected ? p.uc.after : p.uc.before,
      ...p.characters.map((c) => (c.selected ? c.after : c.before)),
    ];
    return parts.filter((t) => t.trim() !== "").join(", ");
  }

  /**
   * Isolate outfits on the answer under review: restated outfit and hair tags
   * leave the base prompt, unplaced boxes get their grid side, and every box
   * gets the opposite-outfit UC. False when there was nothing to change.
   */
  isolatePending(): boolean {
    const p = this.pending;
    if (!p) return false;
    const before = outfitFields(p);
    const after = isolateOutfits(before, rowPositions(p));
    if (JSON.stringify(after) === JSON.stringify(before)) return false;
    this.pending = withOutfitFields(p, after);
    return true;
  }

  /** Add the opposite-outfit UC alone, for the similar-bodies tip. */
  fillOppositeUc(): void {
    const p = this.pending;
    if (!p) return;
    const f = outfitFields(p);
    this.pending = withOutfitFields(p, { ...f, ucs: withOppositeOutfitUc(f.boxes, f.ucs) });
  }

  /**
   * Settle one overlap chip. `row` is the character row the tag belongs to, or
   * null for a chip on the base prompt (the tag stays in whichever boxes have it).
   */
  resolveOverlap(tag: string, row: number | null): void {
    const p = this.pending;
    if (!p) return;
    const keep = row === null ? null : liveRows(p).indexOf(row);
    this.pending = withOutfitFields(p, keepTagIn(outfitFields(p), tag, keep === -1 ? null : keep));
  }

  /**
   * Isolate outfits on the current prompt, with no request: the result opens
   * in the review as if an answer had proposed it. False when there is nothing
   * to fix, or the model is not V5.
   */
  openIsolateReview(): boolean {
    const variant = naiV5Variant(generation.checkpoint);
    const enabledBoxes = generation.novelaiSettings.characters
      .map((box, index) => ({ box, index }))
      .filter(({ box }) => box.enabled !== false);
    if (!variant || enabledBoxes.filter(({ box }) => box.prompt.trim()).length < 2) return false;
    const base = generation.positivePrompt ?? "";
    const uc = generation.negativePrompt ?? "";
    const pending: NaiEnhancePending = {
      variant,
      language: resolveNaiLanguage(generation.naiEnhanceLanguage, base),
      budget: NAI_VARIANT_BUDGET[variant],
      note: "",
      problems: [],
      canon: [],
      characterRefIds: [],
      selectedCharacterRefIds: [],
      preserveActiveRefs: true,
      stitchPr: false,
      disabledStitchGuideIds: [],
      base: { before: base, after: base, selected: false },
      uc: { before: uc, after: uc, selected: false },
      characters: enabledBoxes.map(({ box, index }) => ({
        before: box.prompt,
        after: box.prompt,
        selected: false,
        targetIndex: index,
        removes: false,
        ucBefore: box.negative_prompt,
        ucAfter: box.negative_prompt,
        sourceCharacterId: box.source_character_id ?? null,
      })),
    };
    const fields = outfitFields(pending);
    const fixed = isolateOutfits(fields, rowPositions(pending));
    // Overlaps between boxes are not auto-fixed (matching clothes can be on
    // purpose), so they still open the review, where their chips settle them.
    if (
      JSON.stringify(fixed) === JSON.stringify(fields) &&
      findOutfitOverlaps(fixed.base, fixed.boxes).length === 0
    ) {
      return false;
    }
    this.openChat("nai");
    this.curate = false;
    this.pending = withOutfitFields(pending, fixed);
    this.view = "review";
    return true;
  }

  toggleBase(): void {
    if (!this.pending) return;
    this.pending = {
      ...this.pending,
      base: { ...this.pending.base, selected: !this.pending.base.selected },
    };
  }

  toggleUc(): void {
    if (!this.pending) return;
    this.pending = {
      ...this.pending,
      uc: { ...this.pending.uc, selected: !this.pending.uc.selected },
    };
  }

  toggleCharacter(i: number): void {
    if (!this.pending) return;
    this.pending = {
      ...this.pending,
      characters: this.pending.characters.map((c, idx) =>
        idx === i ? { ...c, selected: !c.selected } : c,
      ),
    };
  }

  setAll(selected: boolean): void {
    if (!this.pending) return;
    this.pending = {
      ...this.pending,
      base: { ...this.pending.base, selected },
      uc: { ...this.pending.uc, selected },
      characters: this.pending.characters.map((c) => ({ ...c, selected })),
    };
  }

  /**
   * Write the ticked rows and close the window.
   *
   * Character slots are built in one pass rather than through
   * `addNovelAiCharacter`, so that an answer proposing three new characters
   * cannot leave two of them written and the third dropped at the cap.
   */
  apply(): void {
    const p = this.pending;
    if (!p) return;

    this.takeSnapshot(this.curate);

    if (p.base.selected) generation.positivePrompt = p.base.after;
    if (p.uc.selected) generation.negativePrompt = p.uc.after;

    const chars = generation.novelaiSettings.characters.map((c) => ({ ...c }));
    // Deletions are collected and applied after the writes rather than spliced
    // as they are met, so that every `targetIndex` keeps pointing at the box it
    // was built against. Appended slots land past the end and are never in the
    // set, so the filter cannot catch one.
    const dropped = new Set<number>();
    for (const row of p.characters) {
      if (!row.selected) continue;
      if (row.removes) {
        if (row.targetIndex !== null) dropped.add(row.targetIndex);
      } else if (row.targetIndex !== null && row.targetIndex < chars.length) {
        chars[row.targetIndex] = {
          ...chars[row.targetIndex],
          prompt: row.after,
          negative_prompt: row.ucAfter,
          source_character_id: row.sourceCharacterId ?? undefined,
        };
      } else if (chars.length < novelAiMaxCharacters(generation.checkpoint)) {
        chars.push({
          ...createNovelAiCharacter(),
          prompt: row.after,
          negative_prompt: row.ucAfter,
          source_character_id: row.sourceCharacterId ?? undefined,
        });
      }
    }
    const finalChars = chars.filter((_, i) => !dropped.has(i));
    const enabledEntries = finalChars
      .map((box, idx) => ({ box, idx }))
      .filter(({ box }) => box.enabled !== false && box.prompt.trim() !== "");
    const stitchWanted = Boolean(
      p.stitchPr &&
        enabledEntries.length >= 2 &&
        generation.isNovelAi &&
        generation.supportsNovelAiPreciseReference &&
        !p.preserveActiveRefs,
    );

    const canonByTarget = new Map<number, boolean | null>();
    const canonByPrompt = new Map<string, boolean | null>();
    for (const row of p.characters) {
      if (row.removes || !row.selected) continue;
      if (row.targetIndex !== null) canonByTarget.set(row.targetIndex, row.canonCharacter ?? null);
      canonByPrompt.set(row.after.trim(), row.canonCharacter ?? null);
    }

    let orderedStitchSlots: StitchSlotPreview[] = [];
    let shouldStitch = false;
    if (stitchWanted) {
      const stitchPlan = this.resolveStitchPlan({
        boxes: enabledEntries.map((e) => e.box.prompt),
        basePrompt: p.base.selected ? p.base.after : generation.positivePrompt,
        explicitIds: enabledEntries.map((e) => e.box.source_character_id ?? null),
        explicitCanonFlags: enabledEntries.map(
          (e) => canonByTarget.get(e.idx) ?? canonByPrompt.get(e.box.prompt.trim()) ?? null,
        ),
        canonDiffs: p.canon,
        disabledGuideIds: p.disabledStitchGuideIds,
        centers: enabledEntries.map((e) => e.box.center),
        useCoords: generation.novelaiSettings.use_coords,
      });
      if (!stitchPlan.allDirectCanon && stitchPlan.slots.length >= 2) {
        shouldStitch = true;
        orderedStitchSlots = stitchPlan.slots;
        const reorderedEntries = orderedStitchSlots.map((slot) => ({
          box: {
            ...enabledEntries[slot.boxIndex].box,
            source_character_id:
              slot.characterId ?? enabledEntries[slot.boxIndex].box.source_character_id ?? undefined,
          },
        }));
        reorderedEntries.forEach(({ box }, k) => {
          const nextBox = { ...box };
          if (!generation.novelaiSettings.use_coords) {
            nextBox.center = {
              x: Number(((k + 0.5) / reorderedEntries.length).toFixed(2)),
              y: 0.5,
            };
          }
          finalChars[enabledEntries[k].idx] = nextBox;
        });
      }
    }

    generation.updateNovelAiSettings({ characters: finalChars });
    // After the rows, so the avoids land on the undesired content the answer
    // wrote rather than being overwritten by it.
    if (this.curate) generation.applyNovelAiCurate();
    generation.saveSettings();
    this.lastAppliedFingerprint.nai = livePromptFingerprint("nai", this.livePromptSnapshot());
    this.includeExisting = false;

    if (shouldStitch && this.snapshot) {
      const pruned = pruneUnrelatedAttachedCharacterReferences(new Set(), {
        pruneUnlinkedCharacterRefs: true,
      });
      if (pruned.length > 0) {
        this.snapshot.removedCharacterRefs = [
          ...(this.snapshot.removedCharacterRefs ?? []),
          ...pruned,
        ];
      }
      const applySnap = this.snapshot;
      const applyTabId = this.activeTabId;
      const stitchInputSlots: StitchPrSlotInput[] = orderedStitchSlots.map((slot, k) => {
        const liveBox = finalChars[enabledEntries[k].idx];
        return {
          label:
            slot.card?.name.trim() ||
            locale.t("prompt_assistant.nai_field_character", { index: String(k + 1) }),
          boxPrompt: liveBox.prompt,
          boxNegative: liveBox.negative_prompt,
          card: slot.card,
          useGuidePr: slot.guideEnabled,
          isDirectCanon: slot.isDirectCanon,
          canonTag: slot.canonTag,
          stitchSource: slot.stitchSource,
        };
      });
      void runEnhanceStitchPr({
        slots: stitchInputSlots,
        tabId: applyTabId,
        isTabStillActive: () =>
          !applyTabId || !this.activeTabId || this.activeTabId === applyTabId,
        onAttachImage: (image) => {
          if (this.snapshot === applySnap && applySnap) {
            applySnap.addedDirectorRefImages = [
              ...(applySnap.addedDirectorRefImages ?? []),
              image,
            ];
          }
        },
      });
    } else if (
      generation.isNovelAi &&
      generation.supportsNovelAiPreciseReference &&
      this.snapshot &&
      !p.preserveActiveRefs
    ) {
      const promptChanged = p.base.selected || p.characters.some((c) => c.selected);
      const byId = new Map(savedCharacters.characters.map((c) => [c.id, c]));
      const cards = p.selectedCharacterRefIds
        .map((id) => byId.get(id))
        .filter(
          (c): c is SavedCharacter =>
            Boolean(
              c &&
                c.usePreciseReference &&
                effectiveCharacterPreciseReferences(c).length > 0,
            ),
        );
      if (cards.length > 0 || promptChanged) {
        const disabled = new Set(
          p.characterRefIds.filter((id) => !p.selectedCharacterRefIds.includes(id)),
        );
        const untouchedBoxPrompts = p.characters
          .filter((row) => !row.selected && row.before.trim() !== "")
          .map((row) => row.before);
        const keepIds = this.buildKeepCharacterIds(p.answerAt, cards, disabled, untouchedBoxPrompts);
        const output = {
          base: generation.positivePrompt ?? "",
          characters: generation.novelaiSettings.characters
            .filter((c) => c.enabled !== false && c.prompt.trim() !== "")
            .map((c) => c.prompt),
        };
        void this.attachPendingCharacterRefs(cards, this.snapshot, {
          pruneStale: promptChanged,
          keepIds,
          output,
        });
      }
    }

    if (p.answerAt !== undefined && p.base.selected && p.uc.selected && p.characters.every((c) => c.selected)) {
      const appliedIds = new Set((this.meta[p.answerAt]?.appliedRecipes ?? []).map((r) => r.id));
      const active = enhanceRecipes.activeRecipes;
      if (active.length > 0 && active.every((r) => appliedIds.has(r.id))) {
        enhanceRecipes.recordEnhancedFingerprint(
          recipePromptFingerprint(
            {
              positive: joinedUserPrompt(generation.positivePrompt, generation.extraPositiveBoxes),
              negative: joinedUserPrompt(generation.negativePrompt, generation.extraNegativeBoxes),
              characters: generation.novelaiSettings.characters.map((c) => ({
                ...c,
                prompt: stripPromptComments(c.prompt),
                negative_prompt: stripPromptComments(c.negative_prompt),
              })),
            },
            active,
          ),
        );
      }
    }

    this.markApplied(p.answerAt);
    if (p.answerAt !== undefined && this.openMemoryReview(p.answerAt, "nai")) return;
    this.finishApply("nai");
  }

  private takeSnapshot(withSettings = false): void {
    this.snapshot = {
      positivePrompt: generation.positivePrompt,
      negativePrompt: generation.negativePrompt,
      characters: generation.novelaiSettings.characters.map((c) => ({
        ...c,
        center: { ...c.center },
      })),
      curate: withSettings
        ? {
            checkpoint: generation.checkpoint,
            steps: generation.steps,
            cfg: generation.cfg,
            width: generation.width,
            height: generation.height,
            batchSize: generation.batchSize,
            novelaiFields: {
              effort: generation.novelaiSettings.effort,
              quality_toggle: generation.novelaiSettings.quality_toggle,
              quality_preset: generation.novelaiSettings.quality_preset,
              uc_preset: generation.novelaiSettings.uc_preset,
              sampler: generation.novelaiSettings.sampler,
              noise_schedule: generation.novelaiSettings.noise_schedule,
              cfg_rescale: generation.novelaiSettings.cfg_rescale,
              variety_plus: generation.novelaiSettings.variety_plus,
            },
          }
        : undefined,
    };
  }

  /**
   * Close the window once an answer is in the prompt box, the way the Enhance
   * modal always has: the next step is generating. Enhance reopens it on the
   * same conversation.
   */
  private finishApply(flow: EnhanceFlow): void {
    this.close();
    this.undoFlow = flow;
    this.showUndo = true;
    if (this.undoTimer) clearTimeout(this.undoTimer);
    this.undoTimer = setTimeout(() => (this.showUndo = false), UNDO_WINDOW_MS);
  }

  private clearUndo(): void {
    this.snapshot = null;
    this.showUndo = false;
    if (this.undoTimer) clearTimeout(this.undoTimer);
    this.undoTimer = null;
  }

  /**
   * Restore everything the last apply touched, including untouched slots. The
   * conversation keeps the answer: it can be applied again from there.
   */
  undo(): void {
    cancelActiveStitchPr();
    const snap = this.snapshot;
    if (snap) {
      const prev = snap.curate;
      if (prev) {
        if (generation.checkpoint !== prev.checkpoint) generation.selectNovelAiModel(prev.checkpoint);
        generation.steps = prev.steps;
        generation.cfg = prev.cfg;
        generation.width = prev.width;
        generation.height = prev.height;
        generation.batchSize = prev.batchSize;
        generation.updateNovelAiSettings(prev.novelaiFields);
      }
      generation.positivePrompt = snap.positivePrompt;
      generation.negativePrompt = snap.negativePrompt;
      generation.updateNovelAiSettings({ characters: snap.characters });
      if (snap.addedDirectorRefImages?.length) {
        removeDirectorReferencesByImages(snap.addedDirectorRefImages);
      }
      if (snap.removedCharacterRefs?.length) {
        restoreDirectorReferences(snap.removedCharacterRefs);
      }
      generation.saveSettings();
    }
    if (this.undoFlow !== "character") {
      this.lastAppliedFingerprint[this.undoFlow] = null;
    }
    this.clearUndo();
  }
}

export const enhanceChat = new EnhanceChatStore();
