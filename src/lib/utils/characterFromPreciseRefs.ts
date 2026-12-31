/**
 * Workflow for creating a NovelAI saved character card and queuing a 3-view or
 * 4-view turnaround character sheet guided by the currently active Precise
 * References plus optional style chunks, artist styles, and Style PRs.
 */
import { gallery } from "../stores/gallery.svelte.js";
import { generation } from "../stores/generation.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import {
  NOVELAI_ARCHITECTURE,
  savedCharacters,
  type SavedCharacter,
} from "../stores/savedCharacters.svelte.js";
import type { NovelAiDirectorReference } from "../types/index.js";
import {
  buildCharacterDraftFromPreciseRefs,
  mergeSheetPreciseRefs,
  selectActivePreciseRefsForCharacterSheet,
  splitSheetPreciseRefs,
} from "./characterFromPreciseRefsLogic.js";
import {
  generateCharacterPortrait,
  portraitUsesCharacterBox,
  referencePrompts,
  savePortraitExtras,
  type PortraitExtras,
  type SheetTurnaroundViews,
} from "./characterPortrait.js";
import { userScopedKey } from "./ipc.js";
import { NAI_REF_CHARACTER } from "./novelaiModels.js";
import { negativeForExpression, withExpression } from "./portraitExpression.js";

/** Custom window event that opens the character + sheet configuration modal. */
export const OPEN_CREATE_CHARACTER_SHEET_EVENT = "mooshie:open-create-character-sheet";

const SHEET_PREFS_KEY = "mooshieui.characterSheetFromPr.v1";

/** Persisted user choices for the Create character + sheet modal. */
export interface CreateCharacterSheetPrefs {
  sheetViews: SheetTurnaroundViews;
}

/** Options supplied when creating a character and turnaround sheet from active PRs. */
export interface CreateCharacterSheetOptions {
  name?: string;
  sheetViews?: SheetTurnaroundViews;
  extras?: PortraitExtras;
  styleReferences?: readonly NovelAiDirectorReference[];
}

/** Load persisted Create character + sheet options, defaulting to 3 views. */
export function loadCreateCharacterSheetPrefs(): CreateCharacterSheetPrefs {
  try {
    const raw = JSON.parse(localStorage.getItem(userScopedKey(SHEET_PREFS_KEY)) ?? "null");
    if (raw && typeof raw === "object" && (raw.sheetViews === 3 || raw.sheetViews === 4)) {
      return { sheetViews: raw.sheetViews };
    }
  } catch {
    // Storage unavailable: fall back to default 3-view sheet.
  }
  return { sheetViews: 3 };
}

/** Persist Create character + sheet options per user account. */
export function saveCreateCharacterSheetPrefs(prefs: CreateCharacterSheetPrefs): void {
  try {
    localStorage.setItem(
      userScopedKey(SHEET_PREFS_KEY),
      JSON.stringify({ sheetViews: prefs.sheetViews === 4 ? 4 : 3 }),
    );
  } catch {
    // Remembering view count is best-effort.
  }
}

/**
 * Validate active NovelAI Precise Reference eligibility and open the
 * Create character + sheet configuration modal.
 */
export function openCreateCharacterSheetModal(): boolean {
  if (savedCharacters.creatingFromPreciseRefs) return false;
  if (generation.mode === "video") {
    gallery.showToast(locale.t("characters.portrait.no_video"), "error");
    return false;
  }
  if (!generation.checkpoint) {
    gallery.showToast(locale.t("generation.error_no_checkpoint"), "error");
    return false;
  }
  if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) {
    return false;
  }

  const selected = selectActivePreciseRefsForCharacterSheet(
    generation.novelAiModel,
    generation.novelaiSettings.director_references,
    generation.novelaiSettings.vibes.length,
  );
  if (!selected.hasCharacterRef || selected.refs.length === 0) {
    return false;
  }

  window.dispatchEvent(new Event(OPEN_CREATE_CHARACTER_SHEET_EVENT));
  return true;
}

/**
 * Create a NovelAI character card from the active Precise References and submit
 * a 3-view or 4-view turnaround sheet generation whose finished image attaches
 * back to that card as its thumbnail and saved Precise Reference.
 */
export async function createCharacterWithSheetFromActivePreciseRefs(
  options?: CreateCharacterSheetOptions,
): Promise<SavedCharacter | null> {
  if (savedCharacters.creatingFromPreciseRefs) return null;
  if (generation.mode === "video") {
    gallery.showToast(locale.t("characters.portrait.no_video"), "error");
    return null;
  }
  if (!generation.checkpoint) {
    gallery.showToast(locale.t("generation.error_no_checkpoint"), "error");
    return null;
  }
  if (!generation.isNovelAi || !generation.supportsNovelAiPreciseReference) {
    return null;
  }

  const selected = selectActivePreciseRefsForCharacterSheet(
    generation.novelAiModel,
    generation.novelaiSettings.director_references,
    generation.novelaiSettings.vibes.length,
  );
  if (!selected.hasCharacterRef || selected.refs.length === 0) {
    return null;
  }

  const sheetViews: SheetTurnaroundViews = options?.sheetViews === 4 ? 4 : 3;
  const extras: PortraitExtras = options?.extras
    ? {
        artists: options.extras.artists.trim(),
        chunkIds: [...options.extras.chunkIds],
        styleIds: [...options.extras.styleIds],
      }
    : { artists: "", chunkIds: [], styleIds: [] };

  const { characterRefs, styleRefs: activeStyleRefs } = splitSheetPreciseRefs(selected.refs);
  const finalRefs = mergeSheetPreciseRefs(
    characterRefs,
    options?.styleReferences ?? activeStyleRefs,
  );
  if (finalRefs.length === 0) {
    return null;
  }

  savedCharacters.creatingFromPreciseRefs = true;
  let created: SavedCharacter | null = null;
  try {
    const draft = buildCharacterDraftFromPreciseRefs({
      activeRefs: selected.refs,
      positivePrompt: generation.positivePrompt,
      negativePrompt: generation.negativePrompt,
      novelAiCharacters: generation.novelaiSettings.characters,
      savedCharacters: savedCharacters.characters,
      targetArchitecture: NOVELAI_ARCHITECTURE,
      formatDefaultName: (n) => locale.t("characters.extract_box_name", { n: String(n) }),
    });

    const finalName = options?.name?.trim() || draft.name;

    created = savedCharacters.createCharacter(
      {
        name: finalName,
        prompt: draft.prompt,
        negative: draft.negative,
        usePreciseReference: true,
      },
      NOVELAI_ARCHITECTURE,
    );

    const characterBox = portraitUsesCharacterBox();
    const sheetPrompts = referencePrompts(
      {
        prompt: draft.sheetPrompt,
        negative: draft.sheetNegative,
        architecture: NOVELAI_ARCHITECTURE,
      },
      "sheet",
      characterBox,
      sheetViews,
    );
    const showNegative = !generation.disablesNegativePrompt;
    const mainNegative = showNegative
      ? negativeForExpression(sheetPrompts.negative, sheetPrompts.expression, "tags")
      : "";

    const promptsArg = characterBox
      ? {
          positive: sheetPrompts.positive,
          negative: mainNegative,
          character: {
            positive: sheetPrompts.character?.positive ?? "",
            negative: showNegative ? (sheetPrompts.character?.negative ?? "") : "",
          },
        }
      : {
          positive: withExpression(sheetPrompts.positive, sheetPrompts.expression, "tags"),
          negative: mainNegative,
        };

    await generateCharacterPortrait(created, promptsArg, extras, {
      target: "reference",
      framing: "sheet",
      sheetViews,
      expression: sheetPrompts.expression,
      directorReferences: finalRefs,
      referenceDescription: NAI_REF_CHARACTER,
      enablePr: false,
    });

    saveCreateCharacterSheetPrefs({ sheetViews });
    if (options?.extras) {
      savePortraitExtras(extras);
    }

    window.dispatchEvent(new Event("mooshie:open-characters-panel"));
    gallery.showToast(
      locale.t("generation.novelai.reference.create_character_sheet_queued", {
        name: created.name,
        views: String(sheetViews),
      }),
      "info",
    );
    return created;
  } catch (err) {
    if (created) {
      savedCharacters.remove(created.id);
    }
    console.error("Create character sheet from Precise References failed:", err);
    gallery.showToast(err instanceof Error ? err.message : String(err), "error");
    return null;
  } finally {
    savedCharacters.creatingFromPreciseRefs = false;
  }
}
