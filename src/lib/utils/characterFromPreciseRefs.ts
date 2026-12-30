/**
 * One-click workflow to create a NovelAI saved character card and queue a
 * 3-view turnaround character sheet guided by the currently active Precise
 * References.
 */
import { gallery } from "../stores/gallery.svelte.js";
import { generation } from "../stores/generation.svelte.js";
import { locale } from "../stores/locale.svelte.js";
import {
  NOVELAI_ARCHITECTURE,
  savedCharacters,
  type SavedCharacter,
} from "../stores/savedCharacters.svelte.js";
import {
  buildCharacterDraftFromPreciseRefs,
  selectActivePreciseRefsForCharacterSheet,
} from "./characterFromPreciseRefsLogic.js";
import {
  generateCharacterPortrait,
  portraitUsesCharacterBox,
  referencePrompts,
} from "./characterPortrait.js";
import { NAI_REF_CHARACTER } from "./novelaiModels.js";
import { negativeForExpression, withExpression } from "./portraitExpression.js";

/**
 * Create a NovelAI character card from the active Precise References and submit
 * a 3-view turnaround sheet generation whose finished image attaches back to
 * that card as its thumbnail and saved Precise Reference.
 */
export async function createCharacterWithSheetFromActivePreciseRefs(): Promise<SavedCharacter | null> {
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

    created = savedCharacters.createCharacter(
      {
        name: draft.name,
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
      3,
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

    await generateCharacterPortrait(
      created,
      promptsArg,
      { artists: "", chunkIds: [], styleIds: [] },
      {
        target: "reference",
        framing: "sheet",
        sheetViews: 3,
        expression: sheetPrompts.expression,
        directorReferences: selected.refs,
        referenceDescription: NAI_REF_CHARACTER,
        enablePr: false,
      },
    );

    window.dispatchEvent(new Event("mooshie:open-characters-panel"));
    gallery.showToast(
      locale.t("generation.novelai.reference.create_character_sheet_queued", {
        name: created.name,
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
