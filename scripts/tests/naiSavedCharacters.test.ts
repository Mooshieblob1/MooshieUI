import assert from "node:assert/strict";
import test from "node:test";
import {
  NAI_SAVED_CHARACTER_LIMIT,
  naiSavedCharacterDirective,
  selectNaiSavedCharacters,
  type NaiSavedCharacter,
} from "../../src/lib/utils/naiSavedCharacters.ts";

function makeCard(
  index: number,
  overrides: Partial<NaiSavedCharacter> = {},
): NaiSavedCharacter {
  return {
    id: `char-${index}`,
    name: `Character ${index}`,
    prompt: `girl, tag_${index}_hair, tag_${index}_eyes, outfit_${index}`,
    negative: "",
    ...overrides,
  };
}

function makeLargeRoster(
  count = 60,
  overridesByIndex: Record<number, Partial<NaiSavedCharacter>> = {},
): NaiSavedCharacter[] {
  return Array.from({ length: count }, (_, i) => makeCard(i, overridesByIndex[i]));
}

test("selectNaiSavedCharacters preserves original order when within limit and drops blank entries", () => {
  const roster = [
    makeCard(0, { name: "   " }),
    makeCard(1),
    makeCard(2, { prompt: "  \n " }),
    makeCard(3),
    makeCard(4),
  ];
  const selected = selectNaiSavedCharacters(roster, { currentText: "draw Character 4" });
  assert.deepEqual(
    selected.map((c) => c.id),
    ["char-1", "char-3", "char-4"],
  );
});

test("selectNaiSavedCharacters promotes Blob from index 56 on 'replace with blob' and includes card in directive", () => {
  const roster = makeLargeRoster(60, {
    10: { name: "Sylvia", prompt: "sylveon, pink hair, blue eyes, school uniform" },
    56: {
      id: "blob-id",
      name: "Blob",
      prompt: "glossy yellow slime catgirl, yellow slime, slime girl, cat ears",
      negative: "blob (google)",
      notes: "Friendly slimegirl who loves ramen.",
    },
  });

  const selected = selectNaiSavedCharacters(roster, {
    currentText: "replace with blob",
    contextTexts: ["1girl, sylvia, ramen bar"],
  });

  assert.equal(selected.length, NAI_SAVED_CHARACTER_LIMIT);
  assert.equal(selected[0]?.name, "Blob");
  assert.ok(selected.some((c) => c.name === "Sylvia"));

  const directive = naiSavedCharacterDirective(roster, "saved", {
    currentText: "replace with blob",
    contextTexts: ["1girl, sylvia, ramen bar"],
  });
  assert.match(directive, /- Name: Blob\n {2}Appearance: glossy yellow slime catgirl/);
  assert.match(directive, /Avoid: blob \(google\)/);
  assert.match(directive, /Memory:\n {4}Friendly slimegirl who loves ramen\./);
});

test("selectNaiSavedCharacters promotes cards beyond index 40 from history, context, memory, prompt substring, and active PRs", () => {
  const baseRoster = makeLargeRoster(60, {
    50: { name: "Kasumi", prompt: "girl, violet hair, indigo scarf" },
    51: { name: "Renata", prompt: "girl, silver hair, crimson cloak" },
    52: { name: "Tessa", prompt: "girl, ginger hair, green beret" },
    53: { name: "Mirei", prompt: "girl, distinctive_cobalt_twin_drills, white dress" },
    54: { name: "Nadia", prompt: "girl, amber eyes, emerald jacket", notes: "Carries a brass compass." },
    55: { id: "active-pr-55", name: "Oriana", prompt: "girl, ash hair, obsidian coat" },
  });

  // Earlier user turn
  const fromUserHistory = selectNaiSavedCharacters(baseRoster, {
    earlierUserTexts: ["have Kasumi sit at the table"],
  });
  assert.ok(fromUserHistory.some((c) => c.name === "Kasumi"));

  // Earlier assistant turn or existing/live prompt context
  const fromContext = selectNaiSavedCharacters(baseRoster, {
    contextTexts: ["Renata walks under the lantern", "1girl, Tessa, forest"],
  });
  assert.ok(fromContext.some((c) => c.name === "Renata"));
  assert.ok(fromContext.some((c) => c.name === "Tessa"));

  // Saved prompt substring inside context without naming the character
  const fromPromptSubstring = selectNaiSavedCharacters(baseRoster, {
    contextTexts: ["1girl, distinctive_cobalt_twin_drills, white dress, standing"],
  });
  assert.ok(fromPromptSubstring.some((c) => c.name === "Mirei"));

  // Memory notes attached
  const fromMemory = selectNaiSavedCharacters(baseRoster, {});
  assert.ok(fromMemory.some((c) => c.name === "Nadia"));

  // Active Precise Reference id
  const fromActivePr = selectNaiSavedCharacters(baseRoster, {
    activeCharacterIds: ["active-pr-55"],
  });
  assert.ok(fromActivePr.some((c) => c.name === "Oriana"));
});

test("current user text outranks earlier turns and context-only matches when over capacity", () => {
  const roster = makeLargeRoster(65, {
    58: { name: "CurrentPick", prompt: "girl, crimson hair, black jacket" },
    59: { name: "HistoryPick", prompt: "girl, teal hair, white blouse" },
  });

  // Fill 40 context-only hits in indices 0..39
  const contextHits = Array.from({ length: 40 }, (_, i) => `Character ${i}`).join(", ");
  const selected = selectNaiSavedCharacters(roster, {
    currentText: "CurrentPick enters the room",
    earlierUserTexts: ["HistoryPick waits outside"],
    contextTexts: [contextHits],
  });

  assert.equal(selected.length, NAI_SAVED_CHARACTER_LIMIT);
  assert.equal(selected[0]?.name, "CurrentPick");
  assert.equal(selected[1]?.name, "HistoryPick");
});

test("family grouping pulls variants with matched parent and parent with matched variant", () => {
  const roster = makeLargeRoster(60, {
    48: {
      id: "parent-48",
      name: "Julie Evergreen",
      prompt: "girl, chestnut hair, amber eyes, sweater",
    },
    52: {
      id: "variant-52",
      name: "Julie Evergreen (swimsuit)",
      variantOf: "Julie Evergreen",
      parentId: "parent-48",
      prompt: "girl, chestnut hair, amber eyes, blue bikini",
    },
    55: {
      id: "variant-55",
      name: "Dark Julie",
      variantOf: "Julie Evergreen",
      parentId: "parent-48",
      prompt: "girl, black cloak, amber eyes",
    },
  });

  const parentMatched = selectNaiSavedCharacters(roster, {
    currentText: "Julie Evergreen sitting at a cafe",
  });
  assert.ok(parentMatched.some((c) => c.id === "parent-48"));
  assert.ok(parentMatched.some((c) => c.id === "variant-52"));
  assert.ok(parentMatched.some((c) => c.id === "variant-55"));

  const variantMatched = selectNaiSavedCharacters(roster, {
    currentText: "Dark Julie in a forest",
  });
  assert.ok(variantMatched.some((c) => c.id === "variant-55"));
  assert.ok(variantMatched.some((c) => c.id === "parent-48"));
  assert.ok(variantMatched.some((c) => c.id === "variant-52"));
});

test("selectNaiSavedCharacters handles prefixes, derivatives, typos, hyphens, two-letter, and CJK names", () => {
  const roster = makeLargeRoster(60, {
    50: { name: "Natasha", prompt: "girl, blonde hair, trench coat" },
    51: { name: "Blob", prompt: "girl, yellow slime" },
    52: { name: "Reina Lancer", prompt: "girl, silver armor, red eyes" },
    53: { name: "Helper-Chan", prompt: "girl, purple hair, office suit" },
    54: { name: "Yu", prompt: "girl, black bob, round glasses" },
    55: { name: "ゆう", prompt: "girl, brown hair, hoodie" },
  });

  assert.ok(selectNaiSavedCharacters(roster, { currentText: "Nat sits by the window" }).some((c) => c.name === "Natasha"));
  assert.ok(selectNaiSavedCharacters(roster, { currentText: "blobby eating ramen" }).some((c) => c.name === "Blob"));
  assert.ok(selectNaiSavedCharacters(roster, { currentText: "blbo eating ramen" }).some((c) => c.name === "Blob"));
  assert.ok(selectNaiSavedCharacters(roster, { currentText: "riena holding a lance" }).some((c) => c.name === "Reina Lancer"));
  assert.ok(selectNaiSavedCharacters(roster, { currentText: "helper chan at her desk" }).some((c) => c.name === "Helper-Chan"));
  assert.ok(selectNaiSavedCharacters(roster, { currentText: "Yu reading a book" }).some((c) => c.name === "Yu"));
  assert.ok(selectNaiSavedCharacters(roster, { currentText: "ゆうがラーメンを食べている" }).some((c) => c.name === "ゆう"));
});

test("appearance tag overlap promotes a matching character beyond index 40 without naming them", () => {
  const roster = makeLargeRoster(60, {
    56: {
      name: "Blob",
      prompt: "glossy yellow slime catgirl, yellow slime, slime girl, translucent hair",
    },
  });

  const selected = selectNaiSavedCharacters(roster, {
    currentText: "draw a glossy yellow slime catgirl eating ramen",
  });
  assert.ok(selected.some((c) => c.name === "Blob"));
});

test("unmatched requests preserve recency order and legacy two-arg directive still caps at limit", () => {
  const roster = makeLargeRoster(60);
  const selected = selectNaiSavedCharacters(roster, {
    currentText: "a quiet mountain sunrise with mist",
  });
  assert.deepEqual(
    selected.map((c) => c.id),
    Array.from({ length: NAI_SAVED_CHARACTER_LIMIT }, (_, i) => `char-${i}`),
  );

  const directive = naiSavedCharacterDirective(roster, "saved");
  const entryMatches = directive.match(/^- Name: /gm) ?? [];
  assert.equal(entryMatches.length, NAI_SAVED_CHARACTER_LIMIT);
  assert.ok(!directive.includes("- Name: Character 56"));
});
