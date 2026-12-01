import assert from "node:assert/strict";
import test from "node:test";
import {
  generalGenericiseSystemPrompt,
  generalGenericiseUserPrompt,
  hasCurrentPromptContent,
  naiGenericiseSystemPrompt,
  naiGenericiseUserPrompt,
  preserveNaiTextBlock,
  resolveGenericiseSource,
  type GenericiseCurrentPrompt,
} from "../../src/lib/utils/enhanceGenericise.ts";

const EMPTY_CURRENT: GenericiseCurrentPrompt = {
  base: "",
  uc: "",
  characters: [],
  characterUcs: [],
};

test("hasCurrentPromptContent detects base text or filled NAI character boxes", () => {
  assert.equal(hasCurrentPromptContent("nai", EMPTY_CURRENT), false);
  assert.equal(hasCurrentPromptContent("general", EMPTY_CURRENT), false);
  assert.equal(
    hasCurrentPromptContent("general", { ...EMPTY_CURRENT, base: "  1girl, cafe  " }),
    true,
  );
  assert.equal(
    hasCurrentPromptContent("nai", { ...EMPTY_CURRENT, characters: ["", " girl, smiling "] }),
    true,
  );
  assert.equal(
    hasCurrentPromptContent("general", { ...EMPTY_CURRENT, characters: ["girl, smiling"] }),
    false,
  );
});

test("resolveGenericiseSource honours source priority order", () => {
  const filledCurrent: GenericiseCurrentPrompt = {
    base: "1girl, cafe terrace",
    uc: "",
    characters: ["girl, long hair"],
    characterUcs: [],
  };
  const liveAnswer = { at: 10, prompt: "BASE:\n1girl, sunlit cafe", applied: false, hasLiveMeta: true };
  const appliedAnswer = { at: 10, prompt: "BASE:\n1girl, sunlit cafe", applied: true, hasLiveMeta: true };
  const coldAnswer = { at: 10, prompt: "BASE:\n1girl, sunlit cafe", applied: false, hasLiveMeta: false };

  // 1. Explicit answer card click wins over references and current prompt
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      explicitAnswerPrompt: "BASE:\nfrom card",
      referenceCount: 2,
      includeExisting: true,
      current: filledCurrent,
      latestPromptExchange: liveAnswer,
      composerInput: "note",
    }),
    { kind: "answer", prompt: "BASE:\nfrom card" },
  );

  // 2. Attached reference images win over prompt text, carrying includeExisting flag
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 1,
      includeExisting: true,
      current: filledCurrent,
      latestPromptExchange: liveAnswer,
      composerInput: "keep jacket",
    }),
    { kind: "references", includeCurrent: true },
  );
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "general",
      referenceCount: 1,
      includeExisting: false,
      current: filledCurrent,
      latestPromptExchange: liveAnswer,
      composerInput: "",
    }),
    { kind: "references", includeCurrent: false },
  );

  // 3. Ticked Edit current prompt beats unapplied chat answer and keeps composerInput as extra note
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: true,
      current: filledCurrent,
      latestPromptExchange: liveAnswer,
      composerInput: "",
    }),
    { kind: "current" },
  );
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: true,
      current: filledCurrent,
      latestPromptExchange: liveAnswer,
      composerInput: "keep glasses",
    }),
    { kind: "current" },
  );

  // 4. Unticked Edit current prompt + non-empty composer text genericises typed input
  //    rather than hijacking with the old live prompt box or a previous answer
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: filledCurrent,
      latestPromptExchange: liveAnswer,
      composerInput: "Asuna in a cafe",
    }),
    { kind: "input", text: "Asuna in a cafe" },
  );
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: filledCurrent,
      latestPromptExchange: appliedAnswer,
      composerInput: "Asuna in a cafe",
    }),
    { kind: "input", text: "Asuna in a cafe" },
  );
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: filledCurrent,
      latestPromptExchange: coldAnswer,
      composerInput: "Asuna in a cafe",
    }),
    { kind: "input", text: "Asuna in a cafe" },
  );

  // 5. Empty composer + unapplied live chat answer beats unticked current prompt
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: filledCurrent,
      latestPromptExchange: liveAnswer,
      composerInput: "",
    }),
    { kind: "answer", prompt: liveAnswer.prompt },
  );

  // 6. Empty composer + applied/cold answer falls back to current prompt when available
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: filledCurrent,
      latestPromptExchange: appliedAnswer,
      composerInput: "",
    }),
    { kind: "current" },
  );
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: filledCurrent,
      latestPromptExchange: coldAnswer,
      composerInput: "",
    }),
    { kind: "current" },
  );

  // 7. Empty composer + empty current falls back to latest answer (even applied/cold)
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: EMPTY_CURRENT,
      latestPromptExchange: appliedAnswer,
      composerInput: "   ",
    }),
    { kind: "answer", prompt: appliedAnswer.prompt },
  );

  // 8. Composer text alone
  assert.deepEqual(
    resolveGenericiseSource({
      flow: "general",
      referenceCount: 0,
      includeExisting: false,
      current: EMPTY_CURRENT,
      latestPromptExchange: null,
      composerInput: "Asuna in a cafe",
    }),
    { kind: "input", text: "Asuna in a cafe" },
  );

  // 9. Nothing anywhere -> null
  assert.equal(
    resolveGenericiseSource({
      flow: "nai",
      referenceCount: 0,
      includeExisting: false,
      current: EMPTY_CURRENT,
      latestPromptExchange: null,
      composerInput: "   ",
    }),
    null,
  );
});

test("preserveNaiTextBlock keeps original lettering without duplicating", () => {
  const withText = "1girl, cafe\n\nShe sits by a window.\n\nText:\nOpen Daily";
  assert.equal(
    preserveNaiTextBlock(withText, "1girl, cafe\n\nA girl sits by a window."),
    "1girl, cafe\n\nA girl sits by a window.\n\nText:\nOpen Daily",
  );
  const alreadyPresent = "1girl, cafe\n\nA girl sits by a window.\n\nText:\nOpen Daily";
  assert.equal(preserveNaiTextBlock(withText, alreadyPresent), alreadyPresent);
  assert.equal(preserveNaiTextBlock("1girl, cafe", "1girl, cafe"), "1girl, cafe");
});

test("naiGenericiseSystemPrompt includes variant budgets, strip/keep rules, and plain ASCII", () => {
  const fullSys = naiGenericiseSystemPrompt({
    variant: "full",
    ucPreset: 0,
    language: "en",
    keptArtists: ["as109"],
    references: ["pose"],
    structuredJson: false,
    chat: true,
  });
  assert.equal(/[–—]/.test(fullSys), false);
  assert.match(fullSys, /V5 Full \(stay within ~1471 tokens total\)/);
  assert.match(fullSys, /UC preset is Heavy/);
  assert.match(fullSys, /KEPT ARTISTS[\s\S]*as109/);
  assert.match(fullSys, /REFERENCE IMAGES/);
  assert.match(fullSys, /<reply>\.\.\.<\/reply>/);
  assert.match(fullSys, /All character names, OC names, and series/);
  assert.match(fullSys, /All hair colour, hair length, and hairstyle/);
  assert.match(fullSys, /All character-specific clothing, outfits/);

  const curatedJson = naiGenericiseSystemPrompt({
    variant: "curated",
    ucPreset: 3,
    language: "ja",
    references: [],
    structuredJson: true,
    chat: true,
  });
  assert.equal(/[–—]/.test(curatedJson), false);
  assert.match(curatedJson, /V5 Curated \(stay within ~703 tokens total\)/);
  assert.match(curatedJson, /UC preset is None/);
  assert.match(curatedJson, /OUTPUT FORMAT \(JSON ONLY\)/);
  assert.match(curatedJson, /natural language body of the base prompt in Japanese/);
});

test("naiGenericiseUserPrompt formats fields, extra note, raw text, and reference manifest", () => {
  const editUser = naiGenericiseUserPrompt({
    existing: {
      base: "1girl, hatsune miku, cafe",
      uc: "worst quality",
      characters: ["girl, aqua hair, necktie"],
      characterUcs: ["short hair"],
    },
    extraNote: "keep glasses",
    references: ["scene"],
    structuredJson: false,
  });
  assert.match(editUser, /BASE:\n1girl, hatsune miku, cafe/);
  assert.match(editUser, /CHAR 1:\ngirl, aqua hair, necktie/);
  assert.match(editUser, /CHAR 1 UC:\nshort hair/);
  assert.match(editUser, /Additional user note[\s\S]*keep glasses/);
  assert.match(editUser, /1 reference image attached, in this order: image 1 \(scene\)\./);

  const rawUser = naiGenericiseUserPrompt({
    existing: null,
    rawText: "Asuna smiling in rain",
    references: [],
    structuredJson: true,
  });
  assert.match(rawUser, /Asuna smiling in rain/);
  assert.match(rawUser, /JSON output format/);

  const refOnly = naiGenericiseUserPrompt({
    existing: null,
    references: ["", "bg"],
  });
  assert.match(refOnly, /2 reference images attached, in this order: image 1, image 2 \(bg\)\./);
});

test("generalGenericiseSystemPrompt & UserPrompt tailor format per model style", () => {
  const tagsSys = generalGenericiseSystemPrompt({
    style: "tags",
    family: "illustrious",
    references: [],
    chat: true,
  });
  assert.match(tagsSys, /comma-separated list of lowercase Danbooru tags/);
  assert.match(tagsSys, /<reply>/);

  const animaSys = generalGenericiseSystemPrompt({
    style: "anima",
    family: "anima",
    references: [],
    chat: false,
  });
  assert.match(animaSys, /Anima - tags plus one sentence/);
  assert.doesNotMatch(animaSys, /<reply>/);

  const proseSys = generalGenericiseSystemPrompt({
    style: "prose",
    family: "flux2d",
    references: ["pose"],
    chat: true,
  });
  assert.match(proseSys, /natural language prose/);
  assert.match(proseSys, /REFERENCE IMAGES/);
  assert.equal(/[–—]/.test(proseSys), false);

  const user = generalGenericiseUserPrompt({
    sourcePrompt: "1girl, hatsune miku, smiling, beach",
    extraNote: "keep sunhat",
    references: ["ref"],
  });
  assert.match(user, /Current prompt:\n1girl, hatsune miku, smiling, beach/);
  assert.match(user, /Additional user note[\s\S]*keep sunhat/);
  assert.match(user, /image 1 \(ref\)/);
});
