import assert from "node:assert/strict";
import test from "node:test";
import {
  buildCharacterDraftFromPreciseRefs,
  detectSingleSubjectTag,
  selectActivePreciseRefsForCharacterSheet,
} from "../../src/lib/utils/characterFromPreciseRefsLogic.ts";
import { buildTurnaroundCharacterSlots } from "../../src/lib/utils/portraitCharacterBox.ts";
import { PRECISE_REFERENCE_COST } from "../../src/lib/utils/novelaiCost.ts";
import {
  NAI_REF_CHARACTER,
  NAI_REF_CHARACTER_MAIN_OUTFIT,
  NAI_REF_CHARACTER_STYLE,
  NAI_REF_OUTFIT,
  NAI_REF_STYLE,
  NOVELAI_MODELS,
} from "../../src/lib/utils/novelaiModels.ts";

const v5Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-5-full")!;
const v45Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-4-5-full")!;
const v4Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-4-full")!;

const mkRef = (overrides: Record<string, unknown> = {}) => ({
  image: "base64-img",
  description: NAI_REF_CHARACTER,
  strength: 1,
  fidelity: 1,
  enabled: true,
  ...overrides,
});

test("selectActivePreciseRefsForCharacterSheet gates unsupported models, vibes, disabled items, and style-only refs", () => {
  const refs = [
    mkRef({ image: "char-a", description: NAI_REF_CHARACTER }),
    mkRef({ image: "style-a", description: NAI_REF_STYLE }),
    mkRef({ image: "outfit-a", description: NAI_REF_OUTFIT }),
    mkRef({ image: "disabled-a", description: NAI_REF_CHARACTER, enabled: false }),
    mkRef({ image: "   ", description: NAI_REF_CHARACTER }),
  ];

  // V4 Full has no Precise Reference support.
  assert.deepEqual(selectActivePreciseRefsForCharacterSheet(v4Full, refs), {
    refs: [],
    hasCharacterRef: false,
    anlas: 0,
  });

  // Active vibes exclude Precise Reference use.
  assert.deepEqual(selectActivePreciseRefsForCharacterSheet(v5Full, refs, 1), {
    refs: [],
    hasCharacterRef: false,
    anlas: 0,
  });

  // V4.5 skips outfit-only refs, preserves character + style, computes Anlas cost.
  const onV45 = selectActivePreciseRefsForCharacterSheet(v45Full, refs);
  assert.equal(onV45.hasCharacterRef, true);
  assert.equal(onV45.refs.length, 2);
  assert.deepEqual(
    onV45.refs.map((r) => r.image),
    ["char-a", "style-a"],
  );
  assert.equal(onV45.anlas, 2 * PRECISE_REFERENCE_COST);

  // V5 keeps outfit ref alongside character + style.
  const onV5 = selectActivePreciseRefsForCharacterSheet(v5Full, refs);
  assert.equal(onV5.hasCharacterRef, true);
  assert.equal(onV5.refs.length, 3);
  assert.equal(onV5.anlas, 3 * PRECISE_REFERENCE_COST);

  // Pure style-only active refs must not allow character sheet creation.
  const styleOnly = selectActivePreciseRefsForCharacterSheet(v5Full, [
    mkRef({ image: "style-only", description: NAI_REF_STYLE }),
  ]);
  assert.equal(styleOnly.hasCharacterRef, false);
  assert.equal(styleOnly.refs.length, 1);

  // Caps at 8 active refs.
  const many = Array.from({ length: 10 }, (_, i) =>
    mkRef({ image: `img-${i}`, description: NAI_REF_CHARACTER_MAIN_OUTFIT }),
  );
  const capped = selectActivePreciseRefsForCharacterSheet(v5Full, many);
  assert.equal(capped.refs.length, 8);
  assert.equal(capped.anlas, 8 * PRECISE_REFERENCE_COST);
});

test("detectSingleSubjectTag identifies single unambiguous gender subjects", () => {
  assert.equal(detectSingleSubjectTag("1girl, cafe, warm sunlight"), "1girl");
  assert.equal(detectSingleSubjectTag("girl, long silver hair"), "1girl");
  assert.equal(detectSingleSubjectTag("1boy, knight armor"), "1boy");
  assert.equal(detectSingleSubjectTag("1other, android"), "1other");
  assert.equal(detectSingleSubjectTag("1girl, 1boy, holding hands"), null);
  assert.equal(detectSingleSubjectTag("sunny street, bench"), null);
  assert.equal(detectSingleSubjectTag(""), null);
});

test("buildCharacterDraftFromPreciseRefs resolves box override, linked card, prompt subject, and PR-only fallback", () => {
  const saved = [
    {
      id: "c1",
      name: "Character 1",
      prompt: "1girl, silver hair, red eyes",
      negative: "hat",
      architecture: "novelai",
    },
    {
      id: "c2",
      name: "Yue",
      prompt: "1girl, blonde hair, crimson eyes, vampire",
      negative: "sunglasses",
      architecture: "novelai",
    },
  ];
  const formatDefaultName = (n: number) => `Character ${n}`;

  // Priority 1a: explicit target_character_index takes targeted box and cleans count/quality tags.
  const fromExplicitBox = buildCharacterDraftFromPreciseRefs({
    activeRefs: [
      mkRef({ description: NAI_REF_CHARACTER_STYLE, target_character_index: 1, source_character_id: "c2" }),
    ],
    positivePrompt: "2girls, street",
    negativePrompt: "",
    novelAiCharacters: [
      { prompt: "girl, dark hair, masterpiece", negative_prompt: "lowres", enabled: true },
      { prompt: "1girl, green hair, green eyes, masterpiece, hoodie", negative_prompt: "watermark, glasses", enabled: true },
    ],
    savedCharacters: saved,
    targetArchitecture: "novelai",
    formatDefaultName,
  });
  assert.equal(fromExplicitBox.name, "Yue");
  assert.equal(fromExplicitBox.prompt, "green hair, green eyes, hoodie");
  assert.equal(fromExplicitBox.negative, "glasses");
  assert.equal(fromExplicitBox.sheetPrompt, "green hair, green eyes, hoodie");
  assert.equal(fromExplicitBox.sheetNegative, "glasses");

  // Priority 1b: single enabled non-empty box picked when no explicit target index exists.
  const fromSingleEnabledBox = buildCharacterDraftFromPreciseRefs({
    activeRefs: [mkRef({ description: NAI_REF_CHARACTER })],
    positivePrompt: "",
    negativePrompt: "",
    novelAiCharacters: [
      { prompt: "girl, pink hair, beret", negative_prompt: "monochrome", enabled: true },
      { prompt: "boy, unused", negative_prompt: "", enabled: false },
    ],
    savedCharacters: saved,
    targetArchitecture: "novelai",
    formatDefaultName,
  });
  assert.equal(fromSingleEnabledBox.name, "Character 2");
  assert.equal(fromSingleEnabledBox.prompt, "girl, pink hair, beret");
  assert.equal(fromSingleEnabledBox.negative, "monochrome");

  // Priority 2: single shared source_character_id inherits linked card prompt when no single box applies.
  const fromLinkedCard = buildCharacterDraftFromPreciseRefs({
    activeRefs: [
      mkRef({ source_character_id: "c2" }),
      mkRef({ description: NAI_REF_STYLE }),
    ],
    positivePrompt: "1girl, forest",
    negativePrompt: "",
    novelAiCharacters: [],
    savedCharacters: saved,
    targetArchitecture: "novelai",
    formatDefaultName,
  });
  assert.equal(fromLinkedCard.name, "Yue");
  assert.equal(fromLinkedCard.prompt, "1girl, blonde hair, crimson eyes, vampire");
  assert.equal(fromLinkedCard.negative, "sunglasses");
  assert.equal(fromLinkedCard.sheetPrompt, "1girl, blonde hair, crimson eyes, vampire");

  // Priority 3a: unlinked refs + positivePrompt with single gender tag uses count tag and next free sequential name.
  const fromPromptSubject = buildCharacterDraftFromPreciseRefs({
    activeRefs: [mkRef()],
    positivePrompt: "1girl, cafe",
    negativePrompt: "",
    novelAiCharacters: [],
    savedCharacters: saved,
    targetArchitecture: "novelai",
    formatDefaultName,
  });
  assert.equal(fromPromptSubject.name, "Character 2");
  assert.equal(fromPromptSubject.prompt, "1girl");
  assert.equal(fromPromptSubject.sheetPrompt, "1girl");
  assert.equal(fromPromptSubject.negative, "");

  // Priority 3b: unlinked refs + empty prompt uses non-empty card fallback and empty sheetPrompt for PR-only turnaround.
  const fromPrOnly = buildCharacterDraftFromPreciseRefs({
    activeRefs: [mkRef()],
    positivePrompt: "",
    negativePrompt: "",
    novelAiCharacters: [],
    savedCharacters: [],
    targetArchitecture: "novelai",
    formatDefaultName,
  });
  assert.equal(fromPrOnly.name, "Character 1");
  assert.equal(fromPrOnly.prompt, "character");
  assert.equal(fromPrOnly.sheetPrompt, "");
  assert.equal(fromPrOnly.sheetNegative, "");
});

test("buildTurnaroundCharacterSlots handles empty PR-only characterPrompt without leading commas", () => {
  const slots = buildTurnaroundCharacterSlots({
    characterPrompt: "",
    characterNegative: "",
    expression: "",
    style: "tags",
    views: 3,
    includeNegative: true,
  });
  assert.equal(slots.length, 3);
  assert.deepEqual(
    slots.map((s) => s.center.x),
    [0.18, 0.5, 0.82],
  );
  for (const slot of slots) {
    assert.ok(slot.prompt.length > 0);
    assert.ok(!slot.prompt.startsWith(","));
    assert.ok(slot.negative_prompt.length > 0);
  }
});
