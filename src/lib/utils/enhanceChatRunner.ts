/**
 * Sends Enhance chat messages to the prompt assistant and files the answers.
 *
 * The calls live here and not in `enhanceChat`: that is a feature store and
 * may not import the prompt assistant. Each flow builds its request the way
 * the old Enhance modal did (same options, references, memory notes, content
 * checks and validation), with the chat rules switched on so the model can
 * talk back. Every answer that arrives joins the conversation, which is also
 * the session sent back as history, so feedback on an answer the user has not
 * applied ("make her hair longer") revises that answer.
 */

import { connection } from "../stores/connection.svelte.js";
import {
  enhanceChat,
  type ChatAnswerMeta,
  type ChatRequest,
  type EnhanceFlow,
  type NaiEnhanceReference,
} from "../stores/enhanceChat.svelte.js";
import { enhancerSessions } from "../stores/enhancerSessions.svelte.js";
import { enhanceRecipes } from "../stores/enhanceRecipes.svelte.js";
import { gallery } from "../stores/gallery.svelte.js";
import { generation } from "../stores/generation.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import { promptAssistant } from "../stores/promptAssistant.svelte.js";
import { architectureLabel, architecturePromptStyle, NOVELAI_ARCHITECTURE, savedCharacters } from "../stores/savedCharacters.svelte.js";
import { isLlmCancelled } from "./api.js";
import { serializeCharacterChatProposal } from "./characterChat.js";
import {
  buildPendingLearnedFacts,
  characterNotesBlock,
  memoryForRequest,
  parseLearnedLines,
  type LearnedMemory,
  type PendingLearnedFact,
} from "./characterMemory.js";
import { matchCharacterCardsInText } from "./characterPreciseRefLogic.js";
import { clearMinorTerm, naiRequestTexts, promptRequestTexts, rateRequest, savedCharactersForRequest } from "./contentSafety.js";
import { hasLivePromptContent, joinReply } from "./enhanceChat.js";
import { withImageMarker } from "./enhancerSession.js";
import {
  detectRecipeCreationIntent,
  detectRecipeRefineIntent,
  formatRecipeChatSummary,
  matchTargetRecipeForRefine,
  matchTriggeredRecipes,
  renderUserRecipesDirective,
  stripLeakedRecipeSlugs,
  stripNeverUcTags,
  type EnhanceRecipe,
} from "./enhanceRecipes.js";
import {
  resolveGenericiseSource,
  type GeneralGenericiseStyle,
  type GenericiseCurrentPrompt,
  type GenericiseExchangeLike,
} from "./enhanceGenericise.js";
import { buildH3Context } from "./h3Prompt.js";
import { classifyOpenRouterError, mapLlmError } from "./llmError.js";
import { familyUsesTagPrompts } from "./modelFamily.js";
import { extractNaiArtists, restoreNaiArtists } from "./naiArtists.js";
import { resolveNaiLanguage } from "./naiLanguage.js";
import { withOppositeOutfitUc } from "./naiOutfits.js";
import { parseNaiResponse, serializeNaiFields } from "./naiParse.js";
import type { NaiExistingPrompt } from "./naiPrompt.js";
import { NAI_UC_HEAVY, naiV5Variant } from "./novelaiModels.js";
import { naiSavedCharacterDirective, selectNaiSavedCharacters } from "./naiSavedCharacters.js";

/**
 * Whether a message can go out: text, an image, or (general and H3) a
 * current prompt to polish with "Include current prompt" ticked. V5 always
 * needs to be told what to write.
 */
export function canSend(flow: EnhanceFlow): boolean {
  if (flow === "character") {
    return Boolean(enhanceChat.targetCharacterId) && (enhanceChat.input.trim() !== "" || enhanceChat.references.length > 0);
  }
  if (enhanceChat.input.trim() !== "" || enhanceChat.references.length > 0) return true;
  return flow !== "nai" && enhanceChat.includeExisting && !!generation.positivePrompt?.trim();
}

/** Send what is in the composer. */
export async function sendMessage(): Promise<void> {
  const flow = enhanceChat.flow;
  if (enhanceChat.busy || !canSend(flow)) return;
  const includeExisting = flow !== "character" && enhanceChat.includeExisting && enhanceChat.hasLivePrompt(flow);
  const request: ChatRequest = {
    text: enhanceChat.input.trim(),
    references: enhanceChat.references.map((r) => ({ ...r })),
    includeExisting,
  };
  enhanceChat.input = "";
  enhanceChat.references = [];
  enhanceChat.includeExisting = false;
  await run(flow, request);
}

function currentPromptSnapshot(): GenericiseCurrentPrompt {
  const boxes = generation.novelaiSettings.characters.filter((c) => c.enabled !== false);
  return {
    base: generation.positivePrompt ?? "",
    uc: generation.negativePrompt ?? "",
    characters: boxes.map((c) => c.prompt ?? ""),
    characterUcs: boxes.map((c) => c.negative_prompt ?? ""),
  };
}

function latestPromptExchange(flow: "nai" | "general"): GenericiseExchangeLike | null {
  const list = enhanceChat.exchanges(flow);
  for (let i = list.length - 1; i >= 0; i--) {
    const ex = list[i];
    if (ex.prompt.trim()) {
      return {
        at: ex.at,
        prompt: ex.prompt,
        applied: ex.meta?.applied,
        hasLiveMeta: ex.meta !== undefined,
      };
    }
  }
  return null;
}

/** Whether the Genericise shortcut has a prompt or image source to strip and rewrite. */
export function canGenericise(flow: EnhanceFlow): boolean {
  if (flow !== "nai" && flow !== "general") return false;
  const snap = currentPromptSnapshot();
  return (
    resolveGenericiseSource({
      flow,
      referenceCount: enhanceChat.references.length,
      includeExisting: enhanceChat.includeExisting && hasLivePromptContent(flow, snap),
      current: snap,
      latestPromptExchange: latestPromptExchange(flow),
      composerInput: enhanceChat.input,
    }) !== null
  );
}

/**
 * Strip character identity, appearance, and outfit details from a prompt or
 * attached reference image so Precise References can be swapped without
 * rewriting the scene for each character.
 */
export async function genericisePrompt(explicitAnswerPrompt?: string): Promise<void> {
  const flow = enhanceChat.flow;
  if (enhanceChat.busy || (flow !== "nai" && flow !== "general")) return;
  const isAnswerCard = explicitAnswerPrompt !== undefined;
  const note = isAnswerCard ? "" : enhanceChat.input.trim();
  const refs = isAnswerCard ? [] : enhanceChat.references.map((r) => ({ ...r }));
  const snap = currentPromptSnapshot();
  const includeExisting = !isAnswerCard && enhanceChat.includeExisting && hasLivePromptContent(flow, snap);
  const resolved = resolveGenericiseSource({
    flow,
    explicitAnswerPrompt: explicitAnswerPrompt ?? null,
    referenceCount: refs.length,
    includeExisting,
    current: snap,
    latestPromptExchange: latestPromptExchange(flow),
    composerInput: note,
  });
  if (!resolved) return;

  const displayNote = resolved.kind === "input" ? resolved.text : note;
  const displayLabel = displayNote
    ? locale.t("prompt_assistant.genericise_user_label_note", { note: displayNote })
    : locale.t("prompt_assistant.genericise_user_label");
  if (!isAnswerCard) {
    enhanceChat.input = "";
    enhanceChat.references = [];
    enhanceChat.includeExisting = false;
  }
  await run(flow, {
    text: note,
    references: refs,
    includeExisting,
    genericise: {
      explicitAnswerPrompt: isAnswerCard ? explicitAnswerPrompt : null,
      displayLabel,
      resolvedSource: resolved,
      ...(resolved.kind === "current" || (resolved.kind === "references" && resolved.includeCurrent)
        ? { currentSnapshot: snap }
        : {}),
    },
  });
}

/**
 * Ask the newest answer again: the same message, with the canon side switched
 * when `priority` is given. The old answer leaves the conversation first, so
 * the new one is written as if it had never been there.
 */
export async function redoLast(flow: EnhanceFlow, at: number, priority?: "saved" | "canon"): Promise<void> {
  const request = enhanceChat.meta[at]?.request;
  if (!request || enhanceChat.busy) return;
  if (priority) enhanceChat.canonPriority = priority;
  enhanceChat.takeBackLast(flow);
  await run(flow, request);
}

async function run(flow: EnhanceFlow, request: ChatRequest): Promise<void> {
  const tabId = enhanceChat.activeTabId;
  const characterId = flow === "character" ? enhanceChat.targetCharacterId : null;
  const displayText = request.genericise?.displayLabel || request.text;
  const restoreInput = request.genericise ? request.text : undefined;
  const signal = enhanceChat.beginRequest(
    flow,
    displayText,
    request.references,
    tabId,
    characterId,
    restoreInput,
    request.includeExisting,
  );
  try {
    if (flow === "character") {
      await runCharacter(request, characterId, signal, tabId);
      return;
    }
    if (request.genericise) {
      if (flow === "general") await runGenericiseGeneral(request, signal, tabId);
      else if (flow === "nai") await runGenericiseNai(request, signal, tabId);
      return;
    }
    if (flow !== "h3" && detectRecipeCreationIntent(request.text)) {
      await runCreateRecipe(flow, request, signal, tabId);
      return;
    }
    if (flow !== "h3" && detectRecipeRefineIntent(request.text)) {
      const target = matchTargetRecipeForRefine(
        request.text,
        enhanceRecipes.recipes,
        new Set(enhanceRecipes.activeIds),
      );
      if (target) {
        await runRefineRecipe(flow, target, request, signal, tabId);
        return;
      }
    }
    if (flow === "general") await runGeneral(request, signal, tabId);
    else if (flow === "h3") await runH3(request, signal, tabId);
    else await runNai(request, signal, tabId);
  } catch (e) {
    // Stopped on purpose: nothing went wrong, so nothing to say.
    if (signal.aborted || isLlmCancelled(e)) return;
    console.error(`Enhance chat (${flow}) failed:`, e);
    const raw = String(e);
    enhanceChat.fail(
      flow,
      mapLlmError(raw),
      request,
      tabId,
      classifyOpenRouterError(raw, promptAssistant.provider?.provider),
    );
  } finally {
    enhanceChat.endRequest(signal);
  }
}

async function runCreateRecipe(
  flow: EnhanceFlow,
  request: ChatRequest,
  signal: AbortSignal,
  tabId: string | null,
): Promise<void> {
  const recent = enhanceChat
    .exchanges(flow)
    .slice(-6)
    .map((ex) => ({ user: ex.user, reply: ex.reply, prompt: ex.prompt }));
  const images = request.references.map((r) => r.base64);
  const draft = await promptAssistant.createEnhanceRecipe(request.text, recent, signal, images);
  if (signal.aborted) return;
  if (!draft || !draft.intent) {
    enhanceChat.fail(flow, locale.t("prompt_assistant.recipe_distill_failed"), request, tabId);
    return;
  }
  const created = enhanceRecipes.add({
    name: draft.name || "Untitled recipe",
    slug: draft.slug || "",
    scope: draft.scope ?? "any",
    applyMode: draft.applyMode ?? "ai",
    intent: draft.intent,
    include: draft.include ?? "",
    avoid: draft.avoid ?? "",
    neverUc: draft.neverUc ?? "",
    context: draft.context ?? "",
    triggers: draft.triggers ?? [],
  });
  enhanceRecipes.setActive(created.id, true);
  const userText = withImageMarker(request.text, request.references.length, "reference");
  file(flow, request, userText, formatRecipeChatSummary(created), "", { createdRecipeId: created.id }, signal, tabId);
  gallery.showToast(locale.t("prompt_assistant.recipe_saved"), "success");
}

async function runRefineRecipe(
  flow: EnhanceFlow,
  target: EnhanceRecipe,
  request: ChatRequest,
  signal: AbortSignal,
  tabId: string | null,
): Promise<void> {
  const prevSnapshot: EnhanceRecipe = { ...target, triggers: [...target.triggers] };
  const images = request.references.map((r) => r.base64);
  const patch = await promptAssistant.refineEnhanceRecipe(target, request.text, signal, images);
  if (signal.aborted) return;
  if (!patch || !patch.intent) {
    enhanceChat.fail(flow, locale.t("prompt_assistant.recipe_refine_failed"), request, tabId);
    return;
  }
  const updated = enhanceRecipes.update(target.id, patch) ?? target;
  const userText = withImageMarker(request.text, request.references.length, "reference");
  file(flow, request, userText, formatRecipeChatSummary(updated), "", { updatedRecipeId: updated.id }, signal, tabId);
  gallery.showToast(locale.t("prompt_assistant.recipe_updated_chat"), "success", {
    actionLabel: locale.t("prompt_assistant.undo"),
    onAction: () => {
      enhanceRecipes.update(prevSnapshot.id, {
        name: prevSnapshot.name,
        slug: prevSnapshot.slug,
        scope: prevSnapshot.scope,
        intent: prevSnapshot.intent,
        include: prevSnapshot.include,
        avoid: prevSnapshot.avoid,
        neverUc: prevSnapshot.neverUc,
        context: prevSnapshot.context,
        triggers: prevSnapshot.triggers,
      });
    },
    durationMs: 8000,
  });
}

/**
 * Memory notes of the saved characters a request refers to, by id, when the
 * provider gets memory. `texts` is what the request says; `existing` the
 * prompt it edits, whose saved characters count as referred to.
 */
function memoryNotes(texts: string[], existing: string): Map<string, string> {
  if (!promptAssistant.canUseMemory || !enhanceChat.useMemory) return new Map();
  const picks = memoryForRequest(
    savedCharacters.withMemory(savedCharacters.currentCharacters),
    texts,
    existing,
    promptAssistant.memoryBudget,
    texts.filter(Boolean).join(" "),
  );
  return new Map(picks.map((p) => [p.id, p.notes]));
}

/**
 * Save what an answer worked out about the saved characters it was sent
 * (`sentIds`) into their memory, so the next prompt reads it instead of
 * working it out again. The toast offers Undo.
 */
function saveLearned(learned: LearnedMemory[], sentIds: Set<string>): void {
  if (learned.length === 0 || sentIds.size === 0) return;
  const cards = savedCharacters.currentCharacters.filter((c) => sentIds.has(c.id));
  const result = savedCharacters.learnMemory(learned, cards);
  if (!result) return;
  gallery.showToast(locale.t("characters.memory.learned", { list: result.saved.join(", ") }), "success", {
    actionLabel: locale.t("characters.undo"),
    onAction: result.undo,
    durationMs: 8000,
  });
}

/**
 * Build memory persistence metadata for an answer: external providers save
 * learned facts on Apply (with Undo), whereas bundled local models queue them
 * for explicit user review before saving.
 */
function learnedMeta(
  learned: LearnedMemory[],
  sentIds: Set<string>,
  canApply: boolean,
): Partial<ChatAnswerMeta> {
  if (!canApply || learned.length === 0 || sentIds.size === 0) return {};
  if (promptAssistant.usesExternal) {
    return { onApplied: () => saveLearned(learned, sentIds) };
  }
  const cards = savedCharacters.currentCharacters.filter((c) => sentIds.has(c.id));
  const pending = buildPendingLearnedFacts(learned, cards, (c) => savedCharacters.memoryOwner(c));
  if (pending.length === 0) return {};
  return {
    pendingMemory: pending,
    onSaveMemory: (kept: PendingLearnedFact[]) => {
      saveLearned(
        kept.map((item) => ({ name: item.ownerName, file: item.file, fact: item.fact })),
        sentIds,
      );
    },
  };
}

/** File an answer, or say it came back empty. */
function file(
  flow: EnhanceFlow,
  request: ChatRequest,
  user: string,
  reply: string,
  prompt: string,
  meta: ChatAnswerMeta,
  signal: AbortSignal,
  tabId: string | null,
): void {
  if (signal.aborted) return;
  if (!reply.trim() && !prompt.trim()) {
    enhanceChat.fail(flow, locale.t("prompt_assistant.couldnt_enhance"), request, tabId);
    return;
  }
  // The user side is what the session stores; a message of images alone has
  // only their marker, and an empty one (rewrite the current prompt) the text
  // the flow worked from.
  const at = enhanceChat.addAnswer(flow, user || request.text || "…", joinReply(reply, prompt), { ...meta, request }, tabId);
  if (at === null) enhanceChat.fail(flow, locale.t("prompt_assistant.couldnt_enhance"), request, tabId);
}

/**
 * Guard against mixing an unrelated explicit request with an untouched minor
 * prompt sitting in the live editor boxes when "Include current prompt" is off.
 */
function safePassiveLivePrompt(
  texts: readonly string[],
  livePositiveTexts: readonly string[],
): boolean {
  const baseRating = rateRequest(texts);
  if (baseRating === "blocked") return false;
  const withLive = rateRequest(texts, livePositiveTexts);
  if (withLive === "blocked") return false;
  if (baseRating === "explicit" && withLive === "suggestive_minor") return false;
  return true;
}

async function runGeneral(request: ChatRequest, signal: AbortSignal, tabId: string | null): Promise<void> {
  const { text, references: refs } = request;
  const snap = currentPromptSnapshot();
  const includeExisting = Boolean(request.includeExisting && hasLivePromptContent("general", snap));
  const existing = includeExisting ? (generation.positivePrompt ?? "") : null;
  // Saved characters the request refers to bring their memory notes. The
  // minor check reads the notes too, as it does for the V5 roster. Earlier
  // turns of the session are sent along, so they are rated too.
  const earlierUserTurns = enhancerSessions.turns("enhance", tabId ?? undefined).map((t) => t.user);
  const texts = promptRequestTexts(text, existing, earlierUserTurns);
  const rawLive = !existing ? (generation.positivePrompt ?? "").trim() : "";
  const livePrompt = rawLive && safePassiveLivePrompt(texts, [rawLive]) ? rawLive : undefined;
  const notes = memoryNotes(texts, existing ?? "");
  const noted =
    notes.size === 0
      ? []
      : savedCharactersForRequest(
          savedCharacters.currentCharacters
            .filter((c) => notes.has(c.id) || !clearMinorTerm(`${c.name}\n${c.prompt}`))
            .map((c) => ({ id: c.id, name: c.name, prompt: c.prompt, notes: notes.get(c.id) ?? "" })),
          rateRequest(texts),
          texts,
        ).filter((c) => notes.has(c.id));
  const recipeMatchTexts = promptRequestTexts(
    text,
    existing,
    earlierUserTurns.filter((u) => !detectRecipeCreationIntent(u) && !detectRecipeRefineIntent(u)),
  );
  const activeRecipes = matchTriggeredRecipes(
    enhanceRecipes.recipes,
    recipeMatchTexts,
    new Set(enhanceRecipes.activeIds),
  );
  const result = await promptAssistant.rewrite({
    text,
    existing,
    family: generation.modelFamily,
    opts: {
      length: enhanceChat.length,
      include_artists: enhanceChat.includeArtists,
      reference_labels: refs.map((r) => r.label),
      character_notes: characterNotesBlock(noted) || undefined,
      recipes: renderUserRecipesDirective(activeRecipes, "general") || undefined,
      live_prompt: livePrompt,
    },
    images: refs.map((r) => r.base64),
    signal,
    chat: true,
    tabId: tabId ?? undefined,
  });
  const cleanedPrompt = stripLeakedRecipeSlugs(result.prompt, activeRecipes);
  const sentIds = new Set(noted.map((n) => n.id));
  const matchedCharacterIds =
    cleanedPrompt.trim() && generation.isNovelAi && generation.supportsNovelAiPreciseReference
      ? matchCharacterCardsInText(savedCharacters.currentCharacters, [text], {
          base: cleanedPrompt,
        }).map((c) => c.id)
      : [];
  file("general", request, result.sessionUser, result.reply, cleanedPrompt, {
    appliedRecipes:
      activeRecipes.length > 0
        ? activeRecipes.map((r) => ({ id: r.id, name: r.name, slug: r.slug }))
        : undefined,
    ...(matchedCharacterIds.length > 0 ? { matchedCharacterIds } : {}),
    ...learnedMeta(result.learned, sentIds, !!cleanedPrompt.trim()),
  }, signal, tabId);
}

async function runH3(request: ChatRequest, signal: AbortSignal, tabId: string | null): Promise<void> {
  const { text, references } = request;
  const snap = currentPromptSnapshot();
  const includeExisting = Boolean(request.includeExisting && hasLivePromptContent("h3", snap));
  const existing = includeExisting ? (generation.positivePrompt ?? "") : null;
  const earlierH3Turns = enhancerSessions.turns("h3", tabId ?? undefined).map((t) => t.user);
  const texts = promptRequestTexts(text, existing, earlierH3Turns);
  const rawLive = !existing ? (generation.positivePrompt ?? "").trim() : "";
  const livePrompt = rawLive && safePassiveLivePrompt(texts, [rawLive]) ? rawLive : null;
  const result = await promptAssistant.enhanceForH3(
    text,
    buildH3Context({
      variant: generation.videoVariant,
      frames: generation.videoFrameLength,
      hasFirstFrame: !!generation.videoFirstFrame,
      hasLastFrame: !!generation.videoEffectiveLastFrame,
      referenceImageCount: generation.videoRefImageFilenames.length,
    }),
    generation.videoFirstFrame,
    {
      existing,
      livePrompt,
      references: references.map((r) => ({ base64: r.base64, label: r.label })),
      signal,
      chat: true,
      tabId: tabId ?? undefined,
    },
  );
  file("h3", request, result.sessionUser, result.reply, result.text, {
    // A near-miss is still a better start than the prose it replaces, so it is
    // offered with the broken rule named. Idle mode is invisible until it
    // fires, so it is named too, or "the pose never changes" reads as a bug.
    notice: !result.text
      ? null
      : !result.ok
        ? { kind: "warning", text: locale.t("prompt_assistant.h3_format_warning", { rule: result.rule ?? "" }) }
        : result.idle
          ? { kind: "info", text: locale.t("prompt_assistant.h3_idle_applied") }
          : null,
  }, signal, tabId);
}

/**
 * The artist tags "Keep artists" carries through, read off the prompt box.
 * NovelAI writes them bare, so the artist index is loaded first when it can
 * be; without it only `artist:` tags are recognised.
 */
async function keptArtists(prompt = generation.positivePrompt ?? ""): Promise<string[]> {
  if (!generation.naiEnhanceKeepArtists || !prompt.trim()) return [];
  if (connection.artistGalleryManifestUrl) {
    await gallery.loadArtistIndex(connection.artistGalleryManifestUrl);
  }
  return extractNaiArtists(prompt, gallery.artistIndexReady ? gallery.artistTagIndex : null);
}

async function runGenericiseNai(request: ChatRequest, signal: AbortSignal, tabId: string | null): Promise<void> {
  const current = naiV5Variant(generation.checkpoint);
  if (!current) return;
  const snapshot = request.genericise?.currentSnapshot ?? currentPromptSnapshot();
  const source =
    request.genericise?.resolvedSource ??
    resolveGenericiseSource({
      flow: "nai",
      explicitAnswerPrompt: request.genericise?.explicitAnswerPrompt,
      referenceCount: request.references.length,
      includeExisting: Boolean(request.includeExisting && hasLivePromptContent("nai", snapshot)),
      current: snapshot,
      latestPromptExchange: latestPromptExchange("nai"),
      composerInput: request.text,
    });
  if (!source) return;

  const existing: NaiExistingPrompt | null =
    source.kind === "answer"
      ? (() => {
          const parsed = parseNaiResponse(source.prompt);
          return {
            base: parsed.base,
            uc: parsed.uc,
            characters: parsed.characters,
            characterUcs: parsed.characterUcs.map((u) => u ?? ""),
          };
        })()
      : source.kind === "current" || (source.kind === "references" && source.includeCurrent)
        ? snapshot
        : null;
  const rawText = source.kind === "input" ? source.text : undefined;
  const extraNote = source.kind === "input" ? "" : request.text;
  const curate = enhanceChat.curate;
  const variant = curate ? "full" : current;
  const language = resolveNaiLanguage(generation.naiEnhanceLanguage, existing?.base || rawText || request.text);
  const kept = await keptArtists(existing?.base ?? rawText ?? "");
  if (signal.aborted) return;

  const result = await promptAssistant.genericiseForNai(
    {
      existing,
      rawText,
      extraNote,
      variant,
      ucPreset: curate ? NAI_UC_HEAVY : generation.novelaiSettings.uc_preset,
      language,
      references: request.references.map((r) => r.label),
      keptArtists: kept,
      minorRule: generation.naiEnhanceMinorRule,
    },
    request.references.map((r) => r.base64),
    signal,
    true,
  );
  const parsed = result.parsed;
  const prompt = parsed.base.trim()
    ? serializeNaiFields({
        base: restoreNaiArtists(parsed.base, kept),
        uc: parsed.uc,
        characters: parsed.characters,
        characterUcs: parsed.characterUcs.map((u) => u ?? ""),
      })
    : "";
  const sessionUser = withImageMarker(
    request.genericise?.displayLabel || locale.t("prompt_assistant.genericise_user_label"),
    request.references.length,
    "reference",
  );
  file(
    "nai",
    request,
    sessionUser,
    result.reply,
    prompt,
    {
      variant,
      language,
      curate,
      note: parsed.note,
      problems: result.problems,
      preserveActiveRefs: true,
      clearMissingCharacterUcs: true,
    },
    signal,
    tabId,
  );
}

async function runGenericiseGeneral(request: ChatRequest, signal: AbortSignal, tabId: string | null): Promise<void> {
  const snapshot = request.genericise?.currentSnapshot ?? currentPromptSnapshot();
  const source =
    request.genericise?.resolvedSource ??
    resolveGenericiseSource({
      flow: "general",
      explicitAnswerPrompt: request.genericise?.explicitAnswerPrompt,
      referenceCount: request.references.length,
      includeExisting: Boolean(request.includeExisting && hasLivePromptContent("general", snapshot)),
      current: snapshot,
      latestPromptExchange: latestPromptExchange("general"),
      composerInput: request.text,
    });
  if (!source) return;

  const sourcePrompt =
    source.kind === "answer"
      ? source.prompt
      : source.kind === "current" || (source.kind === "references" && source.includeCurrent)
        ? snapshot.base
        : source.kind === "input"
          ? source.text
          : null;
  const extraNote = source.kind === "input" ? "" : request.text;
  const style: GeneralGenericiseStyle =
    generation.modelFamily === "anima"
      ? "anima"
      : generation.isNovelAi || generation.modelFamily === "unknown" || familyUsesTagPrompts(generation.modelFamily)
        ? "tags"
        : "prose";

  const result = await promptAssistant.genericiseForGeneral(
    {
      sourcePrompt,
      extraNote,
      style,
      family: generation.modelFamily,
      references: request.references.map((r) => r.label),
    },
    request.references.map((r) => r.base64),
    signal,
    true,
  );
  const sessionUser = withImageMarker(
    request.genericise?.displayLabel || locale.t("prompt_assistant.genericise_user_label"),
    request.references.length,
    "reference",
  );
  file(
    "general",
    request,
    sessionUser,
    result.reply,
    result.prompt,
    { preserveActiveRefs: true },
    signal,
    tabId,
  );
}

async function runNai(request: ChatRequest, signal: AbortSignal, tabId: string | null): Promise<void> {
  const { text, references: refs } = request;
  const current = naiV5Variant(generation.checkpoint);
  if (!current) return;
  // Curate it switches the model to V5 Full on apply, so the answer targets
  // Full's budget from the start.
  const curate = enhanceChat.curate;
  const variant = curate ? "full" : current;
  const language = resolveNaiLanguage(generation.naiEnhanceLanguage, text);
  const boxes = generation.novelaiSettings.characters.filter((c) => c.enabled !== false);
  const kept = await keptArtists();
  if (signal.aborted) return;
  const snap = currentPromptSnapshot();
  const includeExisting = Boolean(request.includeExisting && hasLivePromptContent("nai", snap));
  // When ticked and non-empty, the message is applied as an explicit edit to
  // these fields. Never construct `existing` when all boxes are empty.
  const existing = includeExisting ? snap : null;
  // Rated here as well as in the store, because only this side has the saved
  // characters themselves: an explicit request leaves out the ones drawn as
  // minors, and refuses when it names one.
  const earlierNaiSessions = enhancerSessions.turns("nai", tabId ?? undefined);
  const earlierNaiTurns = earlierNaiSessions.map((t) => t.user);
  const earlierNaiAssistantTurns = earlierNaiSessions.map((t) => t.assistant);
  const texts = naiRequestTexts(text, existing, earlierNaiTurns);
  const livePrompt =
    !existing && hasLivePromptContent("nai", snap) && safePassiveLivePrompt(texts, [snap.base, ...snap.characters])
      ? snap
      : null;
  const notes = memoryNotes(texts, existing ? [existing.base, ...existing.characters].join("\n") : "");
  const roster = savedCharactersForRequest(
    savedCharacters.currentCharacters.map((c) => ({ ...c, notes: notes.get(c.id) ?? "" })),
    rateRequest(texts),
    texts,
  );
  const activeCharacterIds = generation.novelaiSettings.director_references
    .filter((ref) => ref.enabled !== false && ref.source_character_id)
    .map((ref) => ref.source_character_id as string);
  const selectedRoster = selectNaiSavedCharacters(
    roster.map((c) => ({
      ...c,
      variantOf: c.parentId ? savedCharacters.characters.find((p) => p.id === c.parentId)?.name : undefined,
    })),
    {
      currentText: text,
      earlierUserTexts: earlierNaiTurns,
      contextTexts: [
        ...(existing ? [existing.base, ...existing.characters] : []),
        ...(livePrompt ? [livePrompt.base, ...livePrompt.characters] : []),
        ...earlierNaiAssistantTurns,
      ],
      activeCharacterIds,
    },
  );
  const recipeMatchTexts = naiRequestTexts(
    text,
    existing,
    earlierNaiTurns.filter((u) => !detectRecipeCreationIntent(u) && !detectRecipeRefineIntent(u)),
  );
  const activeRecipes = matchTriggeredRecipes(
    enhanceRecipes.recipes,
    recipeMatchTexts,
    new Set(enhanceRecipes.activeIds),
  );
  const result = await promptAssistant.enhanceForNai(
    text,
    {
      variant,
      // Curate it applies the Heavy preset, so the answer skips what it covers.
      ucPreset: curate ? NAI_UC_HEAVY : generation.novelaiSettings.uc_preset,
      characterCount: boxes.length,
      existing,
      livePrompt,
      language,
      references: refs.map((r) => r.label),
      keptArtists: kept,
      minorRule: generation.naiEnhanceMinorRule,
      recipes: renderUserRecipesDirective(activeRecipes, "nai") || undefined,
      // NovelAI mode, so these are the characters saved under NovelAI.
      savedCharacters: naiSavedCharacterDirective(
        selectedRoster,
        enhanceChat.canonPriority,
      ),
    },
    refs.map((r: NaiEnhanceReference) => r.base64),
    signal,
    true,
    tabId ?? undefined,
  );
  const parsed = result.parsed;
  let prompt = "";
  let matchedCharacterIds: string[] = [];
  if (parsed.base.trim()) {
    const cleanBase = stripLeakedRecipeSlugs(parsed.base, activeRecipes);
    const cleanUc = stripNeverUcTags(stripLeakedRecipeSlugs(parsed.uc, activeRecipes), activeRecipes);
    const cleanChars = parsed.characters.map((c) => stripLeakedRecipeSlugs(c, activeRecipes));
    matchedCharacterIds = matchCharacterCardsInText(roster, [text], {
      base: cleanBase,
      characters: cleanChars,
    }).map((c) => c.id);
    // Each box's own UC: the answer's CHAR n UC line, or the box's current one
    // when it wrote none. Then the other characters' distinctive garments go
    // in automatically, so clothes cannot jump between similar characters even
    // when the answer forgot to keep them apart.
    const charUcs = withOppositeOutfitUc(
      cleanChars,
      cleanChars.map((_, i) => parsed.characterUcs[i] ?? boxes[i]?.negative_prompt ?? ""),
    ).map((u) => stripNeverUcTags(stripLeakedRecipeSlugs(u, activeRecipes), activeRecipes));
    // Stored cleaned, with the kept artists back in: the conversation shows
    // and replays the prompt Apply writes, not the raw answer.
    prompt = serializeNaiFields({
      base: restoreNaiArtists(cleanBase, kept),
      uc: cleanUc,
      characters: cleanChars,
      characterUcs: charUcs,
    });
  }
  const learned = parseLearnedLines(parsed.memory);
  const sentIds = new Set(selectedRoster.filter((c) => c.notes).map((c) => c.id));
  file("nai", request, result.sessionUser, result.reply, prompt, {
    variant,
    language,
    curate,
    note: parsed.note,
    problems: result.problems,
    canon: parsed.canon,
    appliedRecipes:
      activeRecipes.length > 0
        ? activeRecipes.map((r) => ({ id: r.id, name: r.name, slug: r.slug }))
        : undefined,
    ...(matchedCharacterIds.length > 0 ? { matchedCharacterIds } : {}),
    ...learnedMeta(learned, sentIds, !!prompt && result.problems.length === 0),
  }, signal, tabId);
}

async function runCharacter(
  request: ChatRequest,
  characterId: string | null,
  signal: AbortSignal,
  tabId: string | null,
): Promise<void> {
  const card = characterId ? savedCharacters.characters.find((c) => c.id === characterId) : null;
  if (!card) {
    enhanceChat.fail("character", locale.t("characters.chat.missing_character"), request, tabId);
    return;
  }
  const parent = card.parentId
    ? savedCharacters.characters.find((c) => c.id === card.parentId) ?? null
    : null;
  const useMemory = promptAssistant.canUseMemory && enhanceChat.useMemory;
  const historyTurns = enhanceChat.characterTurns(card.id);
  const result = await promptAssistant.chatForCharacter(
    {
      name: card.name,
      prompt: card.prompt,
      negative: card.negative,
      architecture: card.architecture,
      architectureLabel: architectureLabel(card.architecture),
      promptStyle: architecturePromptStyle(card.architecture),
      variantOf: parent ? { name: parent.name, prompt: parent.prompt } : null,
      ...(useMemory
        ? {
            memoryFiles: savedCharacters.memoryOf(card),
            memoryBudgetChars: promptAssistant.memoryBudget.perCharacter,
          }
        : {}),
    },
    request.text,
    historyTurns,
    {
      useMemory,
      referenceLabels: request.references.map((r) => r.label),
      images: request.references.map((r) => r.base64),
      naiVariant:
        card.architecture === NOVELAI_ARCHITECTURE
          ? (naiV5Variant(generation.checkpoint) ?? "full")
          : null,
      signal,
    },
  );
  if (signal.aborted) return;
  enhanceChat.noteCharacterDropped(card.id, result.droppedTurns);
  const serialized = result.proposal ? serializeCharacterChatProposal(result.proposal) : "";
  const learned = result.proposal?.memory ?? [];
  file(
    "character",
    request,
    result.sessionUser,
    result.reply,
    serialized,
    {
      characterTargetId: card.id,
      ...learnedMeta(learned, new Set([card.id]), !!serialized),
    },
    signal,
    tabId,
  );
}
