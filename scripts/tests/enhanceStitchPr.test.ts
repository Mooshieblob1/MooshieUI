import assert from "node:assert/strict";
import test from "node:test";
import {
  buildNeutralFullBodyShotPrompt,
  computeLeftToRightOrder,
  estimateStitchPrAnlas,
  parseHorizontalPlacementRank,
  resolveEnhanceBoxCharacters,
  type StitchSavedCharacterLike,
} from "../../src/lib/utils/enhanceStitchPrLogic.ts";
import {
  parseNaiEnvelope,
  parseNaiResponse,
  serializeNaiFields,
} from "../../src/lib/utils/naiParse.ts";
import { naiRewriteSystemPromptParts } from "../../src/lib/utils/naiPrompt.ts";

const CARDS: StitchSavedCharacterLike[] = [
  {
    id: "alice",
    name: "Alice",
    prompt: "1girl, silver hair, long hair, blue eyes, mage hat, blue dress, white apron",
    negative: "green eyes, pink dress",
    parentId: null,
  },
  {
    id: "alice-swim",
    name: "Alice (swimsuit)",
    prompt: "1girl, silver hair, long hair, blue eyes, blue bikini",
    negative: "school uniform",
    parentId: "alice",
  },
  {
    id: "bob",
    name: "Bob",
    prompt: "1boy, short black hair, amber eyes, red jacket, black pants",
    negative: "long hair",
    parentId: null,
  },
];

test("resolveEnhanceBoxCharacters binds explicit CHAR n SAVED names 1-to-1 and falls back cleanly", () => {
  const boxes = [
    "girl, silver hair, blue eyes, evening gown",
    "boy, short black hair, red jacket",
    "girl, pink hair, yellow hoodie",
  ];
  const resolved = resolveEnhanceBoxCharacters(
    boxes,
    ["Alice", null, null],
    CARDS,
    ["Alice and Bob with a new girl"],
    (n) => `Character ${n}`,
  );
  assert.deepEqual(
    resolved.map((r) => ({ id: r.characterId, label: r.label })),
    [
      { id: "alice", label: "Alice" },
      { id: "bob", label: "Bob" },
      { id: null, label: "Character 3" },
    ],
  );

  // Explicit variant name selects the variant card, while a second box cannot steal the same family.
  const variantAndDup = resolveEnhanceBoxCharacters(
    ["girl, silver hair, blue bikini", "girl, silver hair, red ribbon"],
    ["Alice (swimsuit)", null],
    CARDS,
    [],
    (n) => `Character ${n}`,
  );
  assert.equal(variantAndDup[0].characterId, "alice-swim");
  assert.equal(variantAndDup[1].characterId, null);
  assert.equal(variantAndDup[1].label, "Character 2");
});

test("parseHorizontalPlacementRank and computeLeftToRightOrder sort scenes left to right", () => {
  assert.equal(parseHorizontalPlacementRank("girl, smiling, blue dress"), null);
  assert.ok(
    (parseHorizontalPlacementRank("girl, on the left") ?? 99) <
      (parseHorizontalPlacementRank("boy, on the right") ?? -1),
  );
  assert.ok(
    (parseHorizontalPlacementRank("girl, first from left") ?? 99) <
      (parseHorizontalPlacementRank("boy, third from left") ?? -1),
  );

  // Without explicit placement cues, preserves input box order.
  assert.deepEqual(
    computeLeftToRightOrder([
      { prompt: "girl, smiling, standing" },
      { prompt: "boy, waving, standing" },
    ]),
    [0, 1],
  );

  // With explicit right -> left wording (including compound tags), swaps order left to right.
  assert.deepEqual(
    computeLeftToRightOrder([
      { prompt: "girl, standing on the right, red dress" },
      { prompt: "boy, standing on the left, blue coat" },
    ]),
    [1, 0],
  );
  // Facing/looking gaze tags do not count as left-right frame composition cues.
  assert.equal(parseHorizontalPlacementRank("girl, looking left, facing right"), null);

  // Custom center.x coordinates override prompt placement when useCoords is active.
  assert.deepEqual(
    computeLeftToRightOrder(
      [
        { prompt: "girl, center", center: { x: 0.78, y: 0.5 } },
        { prompt: "boy, center", center: { x: 0.22, y: 0.5 } },
      ],
      true,
    ),
    [1, 0],
  );
});

test("buildNeutralFullBodyShotPrompt honors scene outfit vs saved fallback and strips dynamic cues", () => {
  // Box specifies a scene outfit -> keeps kimono, skips Alice's saved dress/apron, strips dynamic tags.
  const withSceneOutfit = buildNeutralFullBodyShotPrompt({
    boxPrompt:
      "girl, silver hair, red kimono, holding tea cup, sitting, smiling, on the left, indoors",
    boxNegative: "hat, kimono",
    savedCard: {
      prompt: "1girl, silver hair, blue eyes, blue dress, white apron",
      negative: "green eyes, apron",
    },
    useCharacterBox: true,
  });
  assert.equal(withSceneOutfit.hasSceneOutfit, true);
  assert.match(withSceneOutfit.positive, /^1girl, solo, full body, standing, .*white background/);
  assert.match(withSceneOutfit.characterPrompt, /silver hair/);
  assert.match(withSceneOutfit.characterPrompt, /red kimono/);
  assert.equal(withSceneOutfit.characterPrompt.includes("blue dress"), false);
  assert.equal(withSceneOutfit.characterPrompt.includes("sitting"), false);
  assert.equal(withSceneOutfit.characterPrompt.includes("holding tea cup"), false);
  assert.equal(withSceneOutfit.characterPrompt.includes("on the left"), false);
  assert.equal(withSceneOutfit.characterPrompt.includes("smiling"), false);
  // Clashing negative (`kimono`) is dropped while non-clashing negatives remain.
  assert.equal(withSceneOutfit.characterNegative.includes("kimono"), false);
  assert.match(withSceneOutfit.characterNegative, /green eyes/);

  // Box omits clothing -> falls back to saved card's blue dress and white apron.
  const withFallbackOutfit = buildNeutralFullBodyShotPrompt({
    boxPrompt: "girl, looking back, happy, walking",
    boxNegative: "",
    savedCard: {
      prompt: "1girl, silver hair, blue eyes, blue dress, white apron",
      negative: "green eyes",
    },
    useCharacterBox: false,
  });
  assert.equal(withFallbackOutfit.hasSceneOutfit, false);
  assert.match(withFallbackOutfit.positive, /blue dress/);
  assert.match(withFallbackOutfit.positive, /white apron/);
  assert.match(withFallbackOutfit.positive, /white background/);
  assert.equal(withFallbackOutfit.characterPrompt, "");
});

test("estimateStitchPrAnlas calculates total cost across neutral shots", () => {
  const nonOpusNoGuides = estimateStitchPrAnlas({
    guideRefCounts: [0, 0],
    steps: 23,
    isOpus: false,
    opusExhausted: false,
  });
  const opusWithGuides = estimateStitchPrAnlas({
    guideRefCounts: [1, 2],
    steps: 23,
    isOpus: true,
    opusExhausted: false,
  });
  assert.ok(nonOpusNoGuides > 0);
  // With Opus active (free base generation for 832x1216 <= 1MP at <=28 steps), cost is 5 Anlas * (1 + 2 guide PRs) = 15.
  assert.equal(opusWithGuides, 15);
});

test("naiParse extracts CHAR n SAVED and JSON saved_character without leaking into serialized prompts", () => {
  const rawLabelled = [
    "BASE:",
    "2girls, white cafe",
    "",
    "UC:",
    "bad anatomy",
    "",
    "CHAR 1:",
    "girl, silver hair, red hoodie, on the left",
    "CHAR 1 UC:",
    "green eyes",
    "CHAR 1 SAVED: Alice",
    "",
    "CHAR 2:",
    "girl, black hair, yellow sweater, on the right",
    "CHAR 2 SAVED: Bob",
  ].join("\n");

  const parsed = parseNaiResponse(rawLabelled);
  assert.deepEqual(parsed.characters, [
    "girl, silver hair, red hoodie, on the left",
    "girl, black hair, yellow sweater, on the right",
  ]);
  assert.deepEqual(parsed.characterSavedNames, ["Alice", "Bob"]);
  assert.equal(parsed.characterUcs[0], "green eyes");

  const serialized = serializeNaiFields({
    base: parsed.base,
    uc: parsed.uc,
    characters: parsed.characters,
    characterUcs: parsed.characterUcs,
  });
  assert.equal(/SAVED:/i.test(serialized), false);

  const jsonRaw = JSON.stringify({
    base_tags: "1girl, 1boy, park",
    base_prose: "Two friends walk side by side.",
    characters: [
      { prompt: "girl, blue eyes, on the left", uc: "red eyes", saved_character: "Alice" },
      { prompt: "boy, black hair, on the right", saved_character: "Bob" },
    ],
    uc: "",
    note: "",
    reply: "Here is the scene.",
  });
  const env = parseNaiEnvelope(jsonRaw);
  assert.equal(env.reply, "Here is the scene.");
  assert.deepEqual(env.parsed.characterSavedNames, ["Alice", "Bob"]);
});

test("naiRewriteSystemPromptParts places Stitch PR directive strictly in dynamic output", () => {
  const baseCtx = {
    variant: "full" as const,
    ucPreset: 0,
    characterCount: 2,
    existing: null,
    language: "en" as const,
    references: [],
    inSession: false,
  };
  const withoutStitch = naiRewriteSystemPromptParts({ ...baseCtx, stitchPr: false });
  const withStitch = naiRewriteSystemPromptParts({ ...baseCtx, stitchPr: true });

  assert.equal(withStitch.cached, withoutStitch.cached);
  assert.equal(/MULTI-CHARACTER STITCHED REFERENCE/.test(withoutStitch.dynamic), false);
  assert.equal(/MULTI-CHARACTER STITCHED REFERENCE/.test(withStitch.dynamic), true);
  assert.equal(/CHAR n SAVED:/.test(withStitch.dynamic), true);
});
