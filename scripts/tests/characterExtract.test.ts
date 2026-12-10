import assert from "node:assert/strict";
import test from "node:test";
import {
  applyCharacterNames,
  boxCharacters,
  characterExtractRequest,
  characterNamingRequest,
  groundExtracted,
  isTagPrompt,
  relevantSavedHints,
  type ExtractedCharacter,
} from "../../src/lib/utils/characterExtract.ts";
import { findDuplicate } from "../../src/lib/utils/characterDuplicates.ts";

const found = (name: string, prompt: string, negative = "", sameAs = ""): ExtractedCharacter => ({
  name,
  prompt,
  negative,
  sameAs,
  variant: "",
});

test("tag prompts and sentence prompts are told apart", () => {
  assert.ok(isTagPrompt("1girl, long pink hair, blue eyes, school uniform, classroom"));
  assert.ok(isTagPrompt("masterpiece, 2girls\nCharacter 1: girl, red hair, fang\nCharacter 2: girl, blue hair"));
  assert.ok(!isTagPrompt("A tall knight with silver hair stands in the rain, holding a lantern, looking at the sky."));
});

test("invented tags, counts, quality and artist tags are dropped from a tag prompt", () => {
  const prompt = "masterpiece, best quality, artist:wlop, 1girl, solo, long pink hair, blue eyes, school uniform, classroom";
  const [ani] = groundExtracted(
    [found("Pink-haired girl", "1girl, long pink hair, blue eyes, school uniform, red ribbon, artist:wlop, masterpiece")],
    prompt,
    "",
  );
  assert.equal(ani.prompt, "long pink hair, blue eyes, school uniform");
});

test("weights, underscores and part of a tag still count as in the prompt", () => {
  const prompt = "1girl, {{long_pink_hair}}, (blue eyes:1.2), 1.3::school uniform::, smile";
  const [ani] = groundExtracted([found("Ani", "long pink hair, blue eyes, school uniform, pink hair")], prompt, "");
  assert.equal(ani.prompt, "long pink hair, blue eyes, school uniform, pink hair");
});

test("a trait the negative prompt rules out never goes into the character prompt", () => {
  const prompt = "1girl, long hair, blue eyes, dress";
  const [ani] = groundExtracted(
    [found("Ani", "long hair, blue eyes, dress, red eyes", "red eyes, lowres, bad anatomy, watermark")],
    prompt,
    "red eyes, lowres, bad anatomy, watermark",
  );
  assert.equal(ani.prompt, "long hair, blue eyes, dress");
  assert.equal(ani.negative, "red eyes");
});

test("tags only another NovelAI character box has are taken off", () => {
  const prompt = "2girls, classroom\nCharacter 1: girl, red hair, fang, hoodie\nCharacter 2: girl, blue hair, glasses, school uniform";
  const result = groundExtracted(
    [
      found("Red-haired girl", "Character 1: girl, red hair, fang, hoodie, glasses"),
      found("Blue-haired girl", "girl, blue hair, glasses, school uniform"),
    ],
    prompt,
    "",
  );
  assert.deepEqual(
    result.map((c) => c.prompt),
    ["girl, red hair, fang, hoodie", "girl, blue hair, glasses, school uniform"],
  );
});

test("a character left with nothing from the prompt is dropped", () => {
  const prompt = "1girl, solo, long hair, red eyes, forest";
  assert.deepEqual(groundExtracted([found("Ghost", "1girl, solo, wings, halo")], prompt, ""), []);
});

test("sentence prompts are passed through untouched", () => {
  const prompt = "A tall knight with silver hair stands in the rain, holding a lantern.";
  const items = [found("Silver-haired knight", "a tall knight with silver hair and a red cape")];
  assert.deepEqual(groundExtracted(items, prompt, ""), items);
});

test("only saved characters the prompt could be about are listed, best first", () => {
  const saved = [
    { name: "Yuu", prompt: "1boy, short black hair, glasses, grey hoodie" },
    { name: "Ani", prompt: "1girl, long blonde hair, twintails, blue eyes, fang" },
    { name: "Hatsune Miku", prompt: "1girl, hatsune miku, aqua hair, twintails" },
    { name: "Unrelated", prompt: "1girl, green hair, witch hat" },
  ];
  const hints = relevantSavedHints("1girl, hatsune miku, twintails, blue eyes, smile", saved);
  assert.deepEqual(
    hints.map((h) => h.name),
    ["Hatsune Miku", "Ani"],
  );
  const request = characterExtractRequest("1girl, hatsune miku, twintails, blue eyes, smile", "", saved);
  assert.ok(!request.prompt.includes("Unrelated") && !request.prompt.includes("Yuu"));
});

test("a same_as hint needs a shared name or two shared tags to count", () => {
  const saved = [
    { id: "a", name: "Ani", prompt: "1girl, long blonde hair, twintails, blue eyes, fang", negative: "" },
    { id: "m", name: "Hatsune Miku", prompt: "1girl, hatsune miku, aqua hair, twintails, aqua eyes", negative: "" },
  ];
  // Only "1girl" and twintails in common, and no shared name: not Ani.
  assert.equal(findDuplicate(found("Pink-haired girl", "1girl, pink hair, twintails, red eyes", "", "Ani"), saved), null);
  // Unnamed but drawn the same way: Ani.
  assert.equal(
    findDuplicate(found("Blonde girl", "long blonde hair, twintails, blue eyes, swimsuit", "", "Ani"), saved)?.id,
    "a",
  );
  // A short form of the name still counts.
  assert.equal(findDuplicate(found("Miku", "aqua hair", "", "Hatsune Miku"), saved)?.id, "m");
});

test("NovelAI character boxes are read as they are, without counts, quality or general UC", () => {
  const boxes = boxCharacters([
    { prompt: "girl, red hair, {{fang}}, hoodie, masterpiece", negative: "lowres, blue hair, bad anatomy" },
    { prompt: "  ", negative: "" },
    { prompt: "boy, 1boy, glasses, artist:wlop, black hair", negative: "" },
  ]);
  assert.deepEqual(
    boxes.map((b) => [b.prompt, b.negative]),
    [
      ["girl, red hair, {{fang}}, hoodie", "blue hair"],
      ["boy, glasses, black hair", ""],
    ],
  );
});

test("names from the assistant fill in by index and never touch the prompts", () => {
  const boxes = boxCharacters([{ prompt: "girl, hatsune miku, twintails", negative: "" }, { prompt: "boy, glasses", negative: "" }]);
  const request = characterNamingRequest(boxes, [{ name: "Hatsune Miku", prompt: "hatsune miku, aqua hair, twintails" }]);
  assert.ok(request.prompt.includes("1. girl, hatsune miku, twintails") && request.system.includes("same_as"));
  const named = applyCharacterNames(
    '{"names":[{"index":2,"name":"Glasses boy"},{"index":1,"name":"Hatsune Miku","same_as":"Hatsune Miku","prompt":"invented"}]}',
    boxes,
  );
  assert.deepEqual(
    named?.map((c) => [c.name, c.prompt, c.sameAs]),
    [
      ["Hatsune Miku", "girl, hatsune miku, twintails", "Hatsune Miku"],
      ["Glasses boy", "boy, glasses", ""],
    ],
  );
  assert.equal(applyCharacterNames("Sure! Here are the names.", boxes), null);
});

import {
  characterUpdateRequest,
  parseCharacterUpdate,
  parseExtractedCharacters,
} from "../../src/lib/utils/characterExtract.ts";
import { characterMergeRequest, parseCharacterMerge } from "../../src/lib/utils/characterMerge.ts";

test("characterUpdateRequest assumes a confirmed match when assumeMatch is enabled", () => {
  const saved = { name: "Ani", prompt: "girl, blonde hair", negative: "" };
  const autoReq = characterUpdateRequest(saved, "girl, blonde hair, ribbon", "", null, false);
  assert.match(autoReq.system, /reply \{"found":false\}/);

  const confirmedReq = characterUpdateRequest(saved, "unrelated summary", "", null, true);
  assert.match(confirmedReq.system, /do NOT reply \{"found":false\}/);
  assert.match(confirmedReq.system, /always treat it as matching/i);
});

test("character extract, update, and merge strip empty placeholders", () => {
  const extracted = parseExtractedCharacters(
    JSON.stringify([
      { name: "Ani", prompt: "girl, blonde hair", negative: "N/A", same_as: "(none)", variant: "none" },
      { name: "Blank", prompt: "(empty)", negative: "" },
    ]),
  );
  assert.deepEqual(extracted, [
    { name: "Ani", prompt: "girl, blonde hair", negative: "", sameAs: "", variant: "" },
  ]);

  assert.deepEqual(
    parseCharacterUpdate('{"found":true,"prompt":"girl, silver hair","negative":"[empty]"}', "red eyes"),
    { prompt: "girl, silver hair", negative: "" },
  );
  assert.equal(parseCharacterUpdate('{"found":true,"prompt":"(empty)","negative":""}', ""), null);

  assert.deepEqual(
    parseCharacterMerge(
      '{"prompt":"2girls, park","negative":"—","character":"girl, red hair","character_negative":"no custom uc"}',
      true,
      "",
    ),
    { prompt: "2girls, park", negative: "", character: "girl, red hair", characterNegative: "" },
  );
});

test("characterMergeRequest adapts instructions for replace vs add in box and non-box modes", () => {
  const char = { name: "Ren", prompt: "boy, black hair, jacket", negative: "glasses" };

  // Box replace with target slot index
  const boxReplaceSlot = characterMergeRequest({
    prompt: "1girl, 1boy, cafe",
    negative: "",
    character: char,
    mode: "replace",
    box: { boxes: ["girl, blonde hair", "boy, red hair"], boxNegative: true, replaceBoxIndex: 1 },
  });
  assert.match(boxReplaceSlot.system, /replace Character #2/i);
  assert.match(boxReplaceSlot.system, /total headcount UNCHANGED/i);
  assert.match(boxReplaceSlot.prompt, /2\. boy, red hair\s+<-- REPLACE THIS CHARACTER/);

  // Box replace with 0 filled boxes (unnamed 1girl in base)
  const boxReplaceBase = characterMergeRequest({
    prompt: "1girl, solo, cafe",
    negative: "",
    character: char,
    mode: "replace",
    box: { boxes: [], boxNegative: true, replaceBoxIndex: null },
  });
  assert.match(boxReplaceBase.system, /do NOT bump 1girl to 2girls/i);
  assert.match(boxReplaceBase.system, /do NOT drop "solo"/i);

  // Box add
  const boxAdd = characterMergeRequest({
    prompt: "1girl, solo, cafe",
    negative: "",
    character: char,
    mode: "add",
    box: { boxes: ["girl, blonde hair"], boxNegative: true },
  });
  assert.match(boxAdd.system, /additional character/i);
  assert.match(boxAdd.system, /drop "solo"/i);

  // Non-box replace with gender target hint
  const nonBoxReplace = characterMergeRequest({
    prompt: "1girl, 1boy, cafe",
    negative: "",
    character: char,
    mode: "replace",
    replaceTargetHint: "1girl",
    box: null,
  });
  assert.match(nonBoxReplace.system, /REPLACING the "1girl" subject/i);
  assert.match(nonBoxReplace.system, /do NOT bump 1girl to 2girls/i);

  // Non-box add
  const nonBoxAdd = characterMergeRequest({
    prompt: "1girl, solo, cafe",
    negative: "",
    character: char,
    mode: "add",
    box: null,
  });
  assert.match(nonBoxAdd.system, /ADDING the saved character as an additional character/i);
  assert.match(nonBoxAdd.system, /drop "solo"/i);
});
