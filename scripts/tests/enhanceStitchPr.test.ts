import assert from "node:assert/strict";
import test from "node:test";
import { effectiveCharacterPreciseReferences } from "../../src/lib/utils/characterPreciseRefLogic.ts";
import {
  buildNeutralFullBodyShotPrompt,
  buildStitchCacheKey,
  classifyStitchSlotCanon,
  computeLeftToRightOrder,
  estimateStitchPrAnlas,
  isAllDirectCanonCast,
  parseDataUrlImageDimensions,
  parseHorizontalPlacementRank,
  resolveCharacterStitchSource,
  resolveEnhanceBoxCharacters,
  type StitchSavedCharacterLike,
} from "../../src/lib/utils/enhanceStitchPrLogic.ts";
import {
  parseNaiEnvelope,
  parseNaiResponse,
  serializeNaiFields,
} from "../../src/lib/utils/naiParse.ts";
import { naiRewriteSystemPromptParts } from "../../src/lib/utils/naiPrompt.ts";

function fakePngDataUrl(width: number, height: number): string {
  const buf = Buffer.alloc(24, 0);
  buf[0] = 0x89;
  buf[1] = 0x50;
  buf[2] = 0x4e;
  buf[3] = 0x47;
  buf[4] = 0x0d;
  buf[5] = 0x0a;
  buf[6] = 0x1a;
  buf[7] = 0x0a;
  buf.write("IHDR", 12, "ascii");
  buf.writeUInt32BE(width, 16);
  buf.writeUInt32BE(height, 20);
  return `data:image/png;base64,${buf.toString("base64")}`;
}

function fakeWebpVp8DataUrl(width: number, height: number): string {
  const buf = Buffer.alloc(32, 0);
  buf.write("RIFF", 0, "ascii");
  buf.writeUInt32LE(24, 4);
  buf.write("WEBP", 8, "ascii");
  buf.write("VP8 ", 12, "ascii");
  buf[23] = 0x9d;
  buf[24] = 0x01;
  buf[25] = 0x2a;
  buf.writeUInt16LE(width & 0x3fff, 26);
  buf.writeUInt16LE(height & 0x3fff, 28);
  return `data:image/webp;base64,${buf.toString("base64")}`;
}

function fakeWebpVp8lDataUrl(width: number, height: number): string {
  const buf = Buffer.alloc(28, 0);
  buf.write("RIFF", 0, "ascii");
  buf.write("WEBP", 8, "ascii");
  buf.write("VP8L", 12, "ascii");
  buf[20] = 0x2f;
  const bits = ((width - 1) & 0x3fff) | (((height - 1) & 0x3fff) << 14);
  buf.writeUInt32LE(bits >>> 0, 21);
  return `data:image/webp;base64,${buf.toString("base64")}`;
}

function fakeWebpVp8xDataUrl(width: number, height: number): string {
  const buf = Buffer.alloc(32, 0);
  buf.write("RIFF", 0, "ascii");
  buf.write("WEBP", 8, "ascii");
  buf.write("VP8X", 12, "ascii");
  const w = width - 1;
  const h = height - 1;
  buf[24] = w & 0xff;
  buf[25] = (w >> 8) & 0xff;
  buf[26] = (w >> 16) & 0xff;
  buf[27] = h & 0xff;
  buf[28] = (h >> 8) & 0xff;
  buf[29] = (h >> 16) & 0xff;
  return `data:image/webp;base64,${buf.toString("base64")}`;
}

function fakeJpegDataUrl(width: number, height: number): string {
  const buf = Buffer.from([
    0xff, 0xd8, // SOI
    0xff, 0xe0, 0x00, 0x06, 0x4a, 0x46, 0x49, 0x46, // short APP0
    0xff, 0xc0, 0x00, 0x0b, 0x08, // SOF0
    (height >> 8) & 0xff, height & 0xff,
    (width >> 8) & 0xff, width & 0xff,
    0x03, 0x01, 0x11, 0x00,
    0xff, 0xd9,
  ]);
  return `data:image/jpeg;base64,${buf.toString("base64")}`;
}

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
  assert.equal(/CHAR n CANON: true/.test(withStitch.dynamic), true);
});

test("parseDataUrlImageDimensions reads PNG, WebP (VP8/VP8L/VP8X), and JPEG headers", () => {
  assert.deepEqual(parseDataUrlImageDimensions(fakePngDataUrl(832, 1216)), { width: 832, height: 1216 });
  assert.deepEqual(parseDataUrlImageDimensions(fakeWebpVp8DataUrl(640, 960)), { width: 640, height: 960 });
  assert.deepEqual(parseDataUrlImageDimensions(fakeWebpVp8lDataUrl(1216, 832)), { width: 1216, height: 832 });
  assert.deepEqual(parseDataUrlImageDimensions(fakeWebpVp8xDataUrl(1408, 704)), { width: 1408, height: 704 });
  assert.deepEqual(parseDataUrlImageDimensions(fakeJpegDataUrl(800, 1200)), { width: 800, height: 1200 });
  assert.equal(parseDataUrlImageDimensions("not a data url"), null);
});

test("resolveCharacterStitchSource prioritizes saved stitchReference, manual frontal refs, and stays isolated from regular PRs", () => {
  const verticalImg = fakeWebpVp8DataUrl(600, 896);
  const sheetImg = fakeWebpVp8lDataUrl(1216, 832);
  const squareAvatar = fakePngDataUrl(1024, 1024);
  const stitchOnly = fakePngDataUrl(832, 1216);

  // Sheet turnaround refs & style refs must NOT be picked; full-body frontal ref is picked.
  const cardWithSheetAndFrontal: StitchSavedCharacterLike & {
    thumbnail: string | null;
    reference: string | null;
  } = {
    id: "dina",
    name: "Dina",
    prompt: "1girl, brown hair",
    negative: "",
    parentId: null,
    thumbnail: squareAvatar,
    reference: squareAvatar,
    preciseReferences: [
      { id: "s1", thumbnail: sheetImg, reference: sheetImg, description: "character", framing: "sheet" },
      { id: "st1", thumbnail: verticalImg, reference: verticalImg, description: "style" },
      { id: "f1", thumbnail: verticalImg, reference: verticalImg, description: "character" },
    ],
  };
  const resolvedFrontal = resolveCharacterStitchSource(cardWithSheetAndFrontal);
  assert.equal(resolvedFrontal?.kind, "frontal_ref");
  assert.equal(resolvedFrontal?.refId, "f1");
  assert.equal(resolvedFrontal?.reference, verticalImg);

  // Saved stitchReference overrides frontal_ref AND never leaks into effectiveCharacterPreciseReferences.
  const withSavedStitch = {
    ...cardWithSheetAndFrontal,
    preciseReferences: [
      { id: "s1", thumbnail: sheetImg, reference: sheetImg, description: "character", framing: "sheet" as const },
    ],
    stitchReference: {
      thumbnail: verticalImg,
      reference: stitchOnly,
      source: "generated" as const,
      updatedAt: 1000,
    },
  };
  const resolvedSaved = resolveCharacterStitchSource(withSavedStitch);
  assert.equal(resolvedSaved?.kind, "saved_stitch");
  assert.equal(resolvedSaved?.reference, stitchOnly);

  const regularPrs = effectiveCharacterPreciseReferences(withSavedStitch);
  assert.equal(regularPrs.length, 1);
  assert.equal(regularPrs[0].id, "s1");

  // Sheet-only card with square avatar returns null (must generate neutral frontal shot).
  assert.equal(
    resolveCharacterStitchSource({
      id: "sheet-only",
      name: "Willow",
      prompt: "1girl, blonde hair",
      negative: "",
      parentId: null,
      thumbnail: squareAvatar,
      reference: squareAvatar,
      preciseReferences: [
        { id: "s1", thumbnail: sheetImg, reference: sheetImg, description: "character" },
      ],
    }),
    null,
  );

  // Card picture fallback only accepts vertical portrait pictures (not square 1:1 portraits).
  assert.equal(
    resolveCharacterStitchSource({
      id: "sq",
      name: "SquarePortrait",
      prompt: "1girl",
      negative: "",
      parentId: null,
      thumbnail: squareAvatar,
      reference: squareAvatar,
    }),
    null,
  );
  const tallCardRes = resolveCharacterStitchSource({
    id: "tall",
    name: "TallCard",
    prompt: "1girl",
    negative: "",
    parentId: null,
    thumbnail: verticalImg,
    reference: verticalImg,
  });
  assert.equal(tallCardRes?.kind, "frontal_card");
});

test("classifyStitchSlotCanon identifies direct canon characters while excluding variants, custom PR cards, and OCs", () => {
  const knownChars = new Set(["frieren", "rem_(re:zero)", "hatsune_miku"]);
  const knownSeries = new Set(["sousou_no_frieren", "re:zero", "pokemon"]);

  // Direct canon character tag matched locally.
  const frierenRes = classifyStitchSlotCanon({
    boxPrompt: "girl, frieren, standing on the left, holding staff",
    basePrompt: "2girls, sousou no frieren",
    card: null,
    knownCharacterTags: knownChars,
    knownCopyrightTags: knownSeries,
  });
  assert.equal(frierenRes.isDirectCanon, true);
  assert.equal(frierenRes.canonTag, "frieren");

  // Character_(series) inferred from series tag in prompt even if absent from top-10k char list.
  const brockRes = classifyStitchSlotCanon({
    boxPrompt: "boy, brock (pokemon), on the right",
    basePrompt: "1girl, 1boy, pokemon",
    card: null,
    knownCharacterTags: knownChars,
    knownCopyrightTags: knownSeries,
  });
  assert.equal(brockRes.isDirectCanon, true);
  assert.equal(brockRes.canonTag, "brock_(pokemon)");

  // Saved variant of a canon character (`parentId !== null`) is excluded!
  const variantRes = classifyStitchSlotCanon({
    boxPrompt: "girl, frieren, black bikini, standing",
    card: {
      id: "frieren-beach",
      name: "Frieren (Swimsuit)",
      prompt: "1girl, frieren, black bikini",
      negative: "",
      parentId: "frieren-card",
    },
    explicitCanon: true,
    knownCharacterTags: knownChars,
    knownCopyrightTags: knownSeries,
  });
  assert.equal(variantRes.isDirectCanon, false);

  // Canon character with custom Precise Reference on card is excluded so user's custom ref is honored!
  const customRefCanon = classifyStitchSlotCanon({
    boxPrompt: "girl, frieren",
    card: {
      id: "frieren-card",
      name: "Frieren",
      prompt: "1girl, frieren",
      negative: "",
      parentId: null,
      preciseReferences: [
        { id: "r1", thumbnail: fakePngDataUrl(832, 1216), reference: fakePngDataUrl(832, 1216) },
      ],
    },
    explicitCanon: true,
    knownCharacterTags: knownChars,
  });
  assert.equal(customRefCanon.isDirectCanon, false);

  // Cosplay is excluded!
  const cosplayRes = classifyStitchSlotCanon({
    boxPrompt: "girl, hatsune miku (cosplay), blue twintails",
    card: null,
    explicitCanon: false,
    knownCharacterTags: knownChars,
  });
  assert.equal(cosplayRes.isDirectCanon, false);

  // Original character card is not canon.
  const ocRes = classifyStitchSlotCanon({
    boxPrompt: "girl, silver hair, red hoodie",
    card: CARDS[0],
    knownCharacterTags: knownChars,
  });
  assert.equal(ocRes.isDirectCanon, false);

  // All-canon vs mixed cast detection.
  assert.equal(isAllDirectCanonCast([frierenRes, brockRes]), true);
  assert.equal(isAllDirectCanonCast([frierenRes, ocRes]), false);
  assert.equal(isAllDirectCanonCast([frierenRes, variantRes]), false);
});

test("buildStitchCacheKey reuses identical casts/sides across scenes and misses when sides or characters change", () => {
  const baseLeft = {
    cardId: "dina",
    stitchSourceFingerprint: "sr:1111222233334444",
    isDirectCanon: false,
    canonTag: null,
    boxPrompt: "girl, brown hair, cafe uniform, on the left",
    cardPrompt: "1girl, brown hair",
    guideEnabled: false,
  };
  const baseRight = {
    cardId: "willow",
    stitchSourceFingerprint: "sr:aaaabbbbccccdddd",
    isDirectCanon: false,
    canonTag: null,
    boxPrompt: "girl, blonde hair, trench coat, on the right",
    cardPrompt: "1girl, blonde hair",
    guideEnabled: false,
  };

  const cafeKey = buildStitchCacheKey([baseLeft, baseRight], "bucket");
  const beachSameOrderKey = buildStitchCacheKey(
    [
      { ...baseLeft, boxPrompt: "girl, brown hair, bikini, holding popsicle, on the left" },
      { ...baseRight, boxPrompt: "girl, blonde hair, sundress, on the right" },
    ],
    "bucket",
  );
  const swappedSidesKey = buildStitchCacheKey([baseRight, baseLeft], "bucket");
  const updatedRefKey = buildStitchCacheKey(
    [{ ...baseLeft, stitchSourceFingerprint: "sr:9999888877776666" }, baseRight],
    "bucket",
  );
  const letterboxKey = buildStitchCacheKey([baseLeft, baseRight], "letterbox");

  assert.equal(cafeKey, beachSameOrderKey);
  assert.notEqual(cafeKey, swappedSidesKey);
  assert.notEqual(cafeKey, updatedRefKey);
  assert.notEqual(cafeKey, letterboxKey);
});

test("estimateStitchPrAnlas charges 0 for reused slots, cached stitches, and all-canon skips", () => {
  // Slot 0 reused (0 Anlas), Slot 1 generates with 2 guide PRs (10 Anlas on Opus).
  assert.equal(
    estimateStitchPrAnlas({
      guideRefCounts: [1, 2],
      reusedSlots: [true, false],
      steps: 23,
      isOpus: true,
      opusExhausted: false,
    }),
    10,
  );
  // Both reused -> 0 Anlas even on non-Opus.
  assert.equal(
    estimateStitchPrAnlas({
      guideRefCounts: [1, 1],
      reusedSlots: [true, true],
      steps: 23,
      isOpus: false,
      opusExhausted: true,
    }),
    0,
  );
  // Cached combined stitch or all-canon skip -> 0 Anlas.
  assert.equal(
    estimateStitchPrAnlas({
      guideRefCounts: [2, 2],
      skipAll: true,
      steps: 23,
      isOpus: false,
      opusExhausted: true,
    }),
    0,
  );
});

test("naiParse parses CHAR n CANON and JSON canon_character without leaking them into serialized prompts", () => {
  const raw = [
    "BASE:",
    "1girl, 1boy",
    "",
    "CHAR 1:",
    "girl, frieren, on the left",
    "CHAR 1 CANON: true",
    "",
    "CHAR 2:",
    "boy, black hair, on the right",
    "CHAR 2 SAVED: Bob",
    "CHAR 2 CANON: false",
  ].join("\n");
  const parsed = parseNaiResponse(raw);
  assert.deepEqual(parsed.characterCanonFlags, [true, false]);
  assert.deepEqual(parsed.characterSavedNames, [null, "Bob"]);
  const serialized = serializeNaiFields({
    base: parsed.base,
    uc: parsed.uc,
    characters: parsed.characters,
    characterUcs: parsed.characterUcs,
  });
  assert.equal(/CANON:/i.test(serialized), false);

  const env = parseNaiEnvelope(
    JSON.stringify({
      base_tags: "2girls",
      base_prose: "Two girls stand together.",
      characters: [
        { prompt: "girl, frieren, left", canon_character: true },
        { prompt: "girl, dina, right", saved_character: "Dina", canon_character: false },
      ],
      uc: "",
      note: "",
      reply: "",
    }),
  );
  assert.deepEqual(env.parsed.characterCanonFlags, [true, false]);
  assert.deepEqual(env.parsed.characterSavedNames, [null, "Dina"]);
});
