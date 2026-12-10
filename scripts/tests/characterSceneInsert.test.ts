import assert from "node:assert/strict";
import test from "node:test";
import {
  analyzeSceneForCharacter,
  applyPlainCharacterInsert,
  bumpCountTagForAdd,
  detectCharacterGender,
  normalizeBoxCharacterPrompt,
  replaceSingleCountTag,
  stripLeadingCountAndSolo,
} from "../../src/lib/utils/characterSceneInsert.ts";

test("detectCharacterGender identifies Danbooru, weighted, and prose subjects without false positives", () => {
  assert.equal(detectCharacterGender("girl, blonde hair"), "girl");
  assert.equal(detectCharacterGender("1girl, hatsune miku"), "girl");
  assert.equal(detectCharacterGender("boy, black hair"), "boy");
  assert.equal(detectCharacterGender("1boy, school uniform"), "boy");
  assert.equal(detectCharacterGender("1other, dragon"), "other");
  assert.equal(detectCharacterGender("(1girl:1.15), red eyes"), "girl");
  assert.equal(detectCharacterGender("1.2::1boy, sword::"), "boy");
  assert.equal(detectCharacterGender("boyfriend shirt, tomboy, cute"), null);
  assert.equal(detectCharacterGender("A young woman standing by a window."), "girl");
  assert.equal(detectCharacterGender("An older man wearing a trench coat."), "boy");
});

test("analyzeSceneForCharacter classifies empty, single, and multi scenes accurately", () => {
  const savedCards = [
    { id: "c1", name: "Yue", prompt: "girl, silver hair, red eyes, black dress", parentId: null },
    { id: "c2", name: "Ren", prompt: "boy, dark hair, glasses, blazer", parentId: null },
  ];

  // Blank prompt and no humans
  assert.equal(
    analyzeSceneForCharacter({ prompt: "", usesBoxes: true, boxes: [], maxBoxes: 6, savedCards }).kind,
    "empty",
  );
  assert.equal(
    analyzeSceneForCharacter({ prompt: "no humans, mountain, sunset", usesBoxes: false, boxes: [], maxBoxes: 0 }).kind,
    "empty",
  );
  // Scenery-only prompt
  assert.equal(
    analyzeSceneForCharacter({ prompt: "scenery, cozy cafe, warm lighting", usesBoxes: true, boxes: [], maxBoxes: 6 }).kind,
    "empty",
  );

  // Single 1girl / 1boy in base prompt (0 boxes)
  const soloGirl = analyzeSceneForCharacter({
    prompt: "1girl, solo, cafe, warm lighting",
    usesBoxes: true,
    boxes: [],
    maxBoxes: 6,
  });
  assert.equal(soloGirl.kind, "single");
  assert.equal(soloGirl.singleBoxIndex, null);
  assert.equal(soloGirl.singleTargetLabel, "1girl");

  const soloBoy = analyzeSceneForCharacter({
    prompt: "1boy, forest, sitting",
    usesBoxes: false,
    boxes: [],
    maxBoxes: 0,
  });
  assert.equal(soloBoy.kind, "single");
  assert.equal(soloBoy.singleTargetLabel, "1boy");

  // 1 filled NovelAI box with disabled box before it preserves real index!
  const oneBoxAfterDisabled = analyzeSceneForCharacter({
    prompt: "1girl, solo, cafe",
    usesBoxes: true,
    boxes: [
      { index: 0, prompt: "disabled stuff", enabled: false },
      { index: 1, prompt: "girl, silver hair, red eyes, black dress", enabled: true },
    ],
    maxBoxes: 6,
    savedCards,
  });
  assert.equal(oneBoxAfterDisabled.kind, "single");
  assert.equal(oneBoxAfterDisabled.singleBoxIndex, 1);
  assert.equal(oneBoxAfterDisabled.singleTargetLabel, "Yue");
  assert.equal(oneBoxAfterDisabled.filledBoxes[0]?.displayNumber, 2);

  // 2 filled boxes -> multi
  const twoBoxes = analyzeSceneForCharacter({
    prompt: "1girl, 1boy, cafe",
    usesBoxes: true,
    boxes: [
      { index: 0, prompt: "girl, silver hair, red eyes, black dress", enabled: true },
      { index: 1, prompt: "boy, dark hair, glasses, blazer", enabled: true },
    ],
    maxBoxes: 6,
    savedCards,
  });
  assert.equal(twoBoxes.kind, "multi");
  assert.equal(twoBoxes.filledBoxes.length, 2);
  assert.equal(twoBoxes.filledBoxes[0]?.label, "Yue");
  assert.equal(twoBoxes.filledBoxes[1]?.label, "Ren");

  // Multi base prompt with 0 boxes
  const multiBase = analyzeSceneForCharacter({
    prompt: "1girl, 1boy, bench",
    usesBoxes: true,
    boxes: [],
    maxBoxes: 6,
  });
  assert.equal(multiBase.kind, "multi");
  assert.deepEqual(
    multiBase.baseCountTags.map((t) => t.raw),
    ["1girl", "1boy"],
  );

  assert.equal(
    analyzeSceneForCharacter({ prompt: "2girls, beach", usesBoxes: false, boxes: [], maxBoxes: 0 }).kind,
    "multi",
  );

  // Natural-language single vs multi
  assert.equal(
    analyzeSceneForCharacter({ prompt: "A girl sitting on a park bench.", usesBoxes: false, boxes: [], maxBoxes: 0 }).kind,
    "single",
  );
  assert.equal(
    analyzeSceneForCharacter({ prompt: "Two girls walking through a rainy street.", usesBoxes: false, boxes: [], maxBoxes: 0 }).kind,
    "multi",
  );

  // All 6 boxes full -> canAddBox is false
  const fullBoxes = Array.from({ length: 6 }, (_, index) => ({
    index,
    prompt: `girl, outfit ${index}`,
    enabled: true,
  }));
  const fullState = analyzeSceneForCharacter({
    prompt: "6+girls",
    usesBoxes: true,
    boxes: fullBoxes,
    maxBoxes: 6,
  });
  assert.equal(fullState.canAddBox, false);
});

test("replaceSingleCountTag and bumpCountTagForAdd preserve multiline prose and Text blocks", () => {
  assert.equal(replaceSingleCountTag("1girl, solo, cafe", "boy"), "1boy, solo, cafe");
  assert.equal(replaceSingleCountTag("1boy, solo, park", "girl"), "1girl, solo, park");
  assert.equal(replaceSingleCountTag("1boy, solo, park", "boy", "girl"), "1boy, solo, park");
  assert.equal(replaceSingleCountTag("1girl, 1boy, cafe", "boy", "girl"), "2boys, cafe");
  assert.equal(replaceSingleCountTag("no humans, forest", "girl"), "1girl, forest");

  const v5 = '1girl, solo, cafe, warm lighting\n\nA girl sits by the window.\n\nText: "Hello!"';
  assert.equal(
    replaceSingleCountTag(v5, "boy"),
    '1boy, solo, cafe, warm lighting\n\nA girl sits by the window.\n\nText: "Hello!"',
  );
  assert.equal(
    bumpCountTagForAdd(v5, "girl"),
    '2girls, cafe, warm lighting\n\nA girl sits by the window.\n\nText: "Hello!"',
  );
  assert.equal(bumpCountTagForAdd("1girl, solo, cafe", "boy"), "1girl, 1boy, cafe");
  assert.equal(bumpCountTagForAdd("5girls, stage", "girl"), "6+girls, stage");
});

test("normalizeBoxCharacterPrompt and stripLeadingCountAndSolo handle count tags properly", () => {
  assert.equal(normalizeBoxCharacterPrompt("1girl, solo, hatsune miku, twintails"), "girl, hatsune miku, twintails");
  assert.equal(stripLeadingCountAndSolo("1girl, solo, hatsune miku, twintails"), "hatsune miku, twintails");
  assert.equal(stripLeadingCountAndSolo("1girl"), "1girl");
});

test("applyPlainCharacterInsert handles NovelAI box replace, add, and full-slot replace", () => {
  const girlCard = { prompt: "1girl, silver hair, red eyes", negative: "short hair" };
  const boyCard = { prompt: "1boy, black hair, suit", negative: "beard" };

  // 0 filled boxes, 1girl in base prompt -> replace puts character in Box 1, keeps 1girl
  const res0 = applyPlainCharacterInsert({
    prompt: "1girl, solo, cafe",
    negative: "lowres",
    usesBoxes: true,
    boxNegative: true,
    boxes: [],
    maxBoxes: 6,
    character: boyCard,
    mode: "replace",
  });
  assert.equal(res0.prompt, "1boy, solo, cafe");
  assert.equal(res0.negative, "lowres");
  assert.deepEqual(res0.boxWrite, { index: -1, prompt: "boy, black hair, suit", negative: "beard" });

  // 1 filled box -> overwrite Box 1 in place without bumping to 2girls
  const res1 = applyPlainCharacterInsert({
    prompt: "1girl, solo, park",
    negative: "",
    usesBoxes: true,
    boxNegative: true,
    boxes: [{ index: 0, prompt: "girl, blonde hair", enabled: true }],
    maxBoxes: 6,
    character: boyCard,
    mode: "replace",
    targetBoxIndex: 0,
  });
  assert.equal(res1.prompt, "1boy, solo, park");
  assert.deepEqual(res1.boxWrite, { index: 0, prompt: "boy, black hair, suit", negative: "beard" });

  // All 6 boxes full -> overwrite Box 3 (index 2) directly
  const fullBoxes = Array.from({ length: 6 }, (_, index) => ({
    index,
    prompt: `girl, outfit ${index}`,
    enabled: true,
  }));
  const resFullReplace = applyPlainCharacterInsert({
    prompt: "6+girls, concert",
    negative: "",
    usesBoxes: true,
    boxNegative: true,
    boxes: fullBoxes,
    maxBoxes: 6,
    character: girlCard,
    mode: "replace",
    targetBoxIndex: 2,
  });
  assert.deepEqual(resFullReplace.boxWrite, { index: 2, prompt: "girl, silver hair, red eyes", negative: "short hair" });

  // Add mode on 1girl -> bumps to 2girls and writes new box
  const resAdd = applyPlainCharacterInsert({
    prompt: "1girl, solo, cafe",
    negative: "",
    usesBoxes: true,
    boxNegative: true,
    boxes: [{ index: 0, prompt: "girl, blonde hair", enabled: true }],
    maxBoxes: 6,
    character: girlCard,
    mode: "add",
  });
  assert.equal(resAdd.prompt, "2girls, cafe");
  assert.deepEqual(resAdd.boxWrite, { index: -1, prompt: "girl, silver hair, red eyes", negative: "short hair" });
});

test("applyPlainCharacterInsert handles non-box replace, saved-card swap, and add", () => {
  const prevCard = { id: "a", prompt: "1girl, blonde hair, ribbon", negative: "black ribbon" };
  const boyCard = { prompt: "1boy, short dark hair, jacket", negative: "hat" };
  const girlCard = { prompt: "1girl, silver hair, red eyes", negative: "long skirt" };

  // Swap out previously inserted saved card and swap its UC too
  const swapped = applyPlainCharacterInsert({
    prompt: "1girl, solo, blonde hair, ribbon, cafe",
    negative: "lowres, black ribbon",
    usesBoxes: false,
    boxNegative: false,
    boxes: [],
    maxBoxes: 0,
    character: boyCard,
    mode: "replace",
    otherSavedCards: [prevCard],
  });
  assert.equal(swapped.prompt, "1boy, solo, short dark hair, jacket, cafe");
  assert.equal(swapped.negative, "lowres, hat");
  assert.equal(swapped.boxWrite, null);

  // Replace unnamed 1girl, solo, cafe with boyCard -> flips 1girl to 1boy, keeps solo
  const replaceUnnamed = applyPlainCharacterInsert({
    prompt: "1girl, solo, cafe",
    negative: "",
    usesBoxes: false,
    boxNegative: false,
    boxes: [],
    maxBoxes: 0,
    character: boyCard,
    mode: "replace",
  });
  assert.equal(replaceUnnamed.prompt, "1boy, solo, short dark hair, jacket, cafe");
  assert.equal(replaceUnnamed.negative, "hat");

  // Add mode bumps count and appends
  const added = applyPlainCharacterInsert({
    prompt: "1girl, solo, cafe",
    negative: "",
    usesBoxes: false,
    boxNegative: false,
    boxes: [],
    maxBoxes: 0,
    character: girlCard,
    mode: "add",
  });
  assert.equal(added.prompt, "2girls, cafe, silver hair, red eyes");
  assert.equal(added.negative, "long skirt");
});
