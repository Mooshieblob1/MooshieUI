import assert from "node:assert/strict";
import test from "node:test";
import {
  characterImageExportFilename,
  decodeBareBase64Bytes,
  decodeBase64PngDataUrl,
  isPngMagicBytes,
  sanitizeCharacterExportSlug,
  sanitizeGalleryFilename,
} from "../../src/lib/utils/characterImageExportLogic.ts";
import {
  autoSheetScale,
  chooseNovelAiSheetCanvas,
  clampCharacterReferenceFidelity,
  clampCharacterReferenceStrength,
  computeDHashFromRgba,
  computeSheetItemRect,
  describeActiveNovelAiDirectorReferences,
  detectSingleCharacterFromMetadata,
  dHashHammingDistance,
  effectiveCharacterPreciseReferences,
  formatActivePreciseRefTargets,
  matchCharacterCardsInText,
  matchDirectorRefCandidate,
  normalizeCharacterReferenceDescription,
  outputCharacterSlotCapacity,
  patchCharacterDirectorReference,
  pruneUnrelatedCharacterReferences,
  reconcileCharacterDirectorReferences,
  removeCharacterDirectorReferences,
  resolveDirectorReferenceCharacterTargets,
  resolveMultiCharSheetLayout,
  summarizeMultiCharPrPlan,
  type DirectorRefEntry,
} from "../../src/lib/utils/characterPreciseRefLogic.ts";
import {
  NAI_REF_CHARACTER,
  NAI_REF_CHARACTER_MAIN_OUTFIT,
  NAI_REF_CHARACTER_STYLE,
  NAI_REF_CHARACTER_STYLE_ANY_OUTFIT,
  NAI_REF_OUTFIT,
  NAI_REF_STYLE,
  NOVELAI_MODELS,
} from "../../src/lib/utils/novelaiModels.ts";

test("effectiveCharacterPreciseReferences prefers dedicated entries and falls back to card picture", () => {
  const empty = effectiveCharacterPreciseReferences({ thumbnail: null, reference: null });
  assert.deepEqual(empty, []);

  const thumbOnly = effectiveCharacterPreciseReferences({
    thumbnail: "data:image/webp;base64,thumb",
    reference: null,
  });
  assert.equal(thumbOnly.length, 1);
  assert.equal(thumbOnly[0].id, "__card__");
  assert.equal(thumbOnly[0].reference, "data:image/webp;base64,thumb");
  assert.equal(thumbOnly[0].description, NAI_REF_CHARACTER);
  assert.equal(thumbOnly[0].strength, 1.0);

  const cardWithBoth = effectiveCharacterPreciseReferences({
    thumbnail: "data:image/webp;base64,thumb",
    reference: "data:image/webp;base64,ref",
  });
  assert.equal(cardWithBoth.length, 1);
  assert.equal(cardWithBoth[0].reference, "data:image/webp;base64,ref");
  assert.equal(cardWithBoth[0].thumbnail, "data:image/webp;base64,thumb");

  const dedicated = effectiveCharacterPreciseReferences({
    thumbnail: "data:image/webp;base64,thumb",
    reference: "data:image/webp;base64,ref",
    preciseReferences: [
      {
        id: "r1",
        thumbnail: "data:image/webp;base64,t1",
        reference: "data:image/webp;base64,f1",
        description: NAI_REF_OUTFIT,
        strength: 2.5,
      },
      {
        id: "r2",
        thumbnail: "data:image/webp;base64,t2",
        reference: "data:image/webp;base64,f2",
        description: NAI_REF_STYLE,
        strength: 0.8,
      },
    ],
  });
  assert.equal(dedicated.length, 2);
  assert.equal(dedicated[0].id, "r1");
  assert.equal(dedicated[1].id, "r2");
});

test("normalizeCharacterReferenceDescription handles V5 vs V4.5 capabilities and invalid inputs", () => {
  assert.equal(
    normalizeCharacterReferenceDescription(NAI_REF_OUTFIT, {
      supportsOutfits: true,
      supportsSameOutfit: true,
    }),
    NAI_REF_OUTFIT,
  );
  assert.equal(
    normalizeCharacterReferenceDescription(NAI_REF_OUTFIT, {
      supportsOutfits: false,
      supportsSameOutfit: false,
    }),
    NAI_REF_CHARACTER,
  );
  assert.equal(
    normalizeCharacterReferenceDescription(NAI_REF_CHARACTER_MAIN_OUTFIT, {
      supportsOutfits: false,
      supportsSameOutfit: false,
    }),
    NAI_REF_CHARACTER,
  );
  assert.equal(
    normalizeCharacterReferenceDescription(NAI_REF_CHARACTER_STYLE_ANY_OUTFIT, {
      supportsOutfits: false,
      supportsSameOutfit: false,
    }),
    NAI_REF_CHARACTER_STYLE,
  );
  assert.equal(
    normalizeCharacterReferenceDescription("bogus", {
      supportsOutfits: true,
      supportsSameOutfit: true,
    }),
    NAI_REF_CHARACTER,
  );
});

test("clampCharacterReferenceStrength and clampCharacterReferenceFidelity clamp bounds and fallbacks", () => {
  assert.equal(clampCharacterReferenceStrength(undefined, 5), 1.0);
  assert.equal(clampCharacterReferenceStrength(Number.NaN, 5), 1.0);
  assert.equal(clampCharacterReferenceStrength(-2, 5), 0);
  assert.equal(clampCharacterReferenceStrength(3.5, 5), 3.5);
  assert.equal(clampCharacterReferenceStrength(3.5, 1), 1);

  assert.equal(clampCharacterReferenceFidelity(undefined), 1.0);
  assert.equal(clampCharacterReferenceFidelity(-0.4), 0);
  assert.equal(clampCharacterReferenceFidelity(1.6), 1);
  assert.equal(clampCharacterReferenceFidelity(0.75), 0.75);
});

test("matchCharacterCardsInText matches names, short/CJK names, variant qualifiers, and tag follow-ups without duplicates", () => {
  const cards = [
    {
      id: "julie",
      name: "Julie",
      prompt: "1girl, blonde hair, green eyes, ribbon",
      parentId: null,
    },
    {
      id: "julie-swim",
      name: "Julie (swimsuit)",
      prompt: "1girl, blonde hair, green eyes, striped bikini",
      parentId: "julie",
    },
    {
      id: "rin",
      name: "Rin",
      prompt: "1girl, short black hair, red scarf, yellow eyes",
      parentId: null,
    },
    {
      id: "sakura",
      name: "桜",
      prompt: "1girl, pink kimono, fox ears",
      parentId: null,
    },
    {
      id: "other",
      name: "Alice Evergreen",
      prompt: "1girl, silver hair, blue eyes, mage hat, wand",
      parentId: null,
    },
  ];

  // Explicit name chooses base card when variant qualifier is absent.
  const baseHit = matchCharacterCardsInText(cards, ["Draw Julie in a cafe"], {
    base: "1girl, cafe",
    characters: ["1girl, blonde hair, green eyes"],
  });
  assert.deepEqual(baseHit.map((c) => c.id), ["julie"]);

  // Explicit variant qualifier prefers the variant card over its parent.
  const variantHit = matchCharacterCardsInText(cards, ["Julie in her swimsuit at the beach"], {
    base: "1girl, beach",
    characters: ["1girl, bikini, blonde hair"],
  });
  assert.deepEqual(variantHit.map((c) => c.id), ["julie-swim"]);

  // Short Latin name and CJK name match cleanly without matching unrelated substrings ("bring").
  const shortAndCjk = matchCharacterCardsInText(cards, ["Draw Rin and 桜 together"], {
    base: "2girls",
    characters: ["1girl, short black hair", "1girl, pink kimono"],
  });
  assert.deepEqual(shortAndCjk.map((c) => c.id), ["rin", "sakura"]);

  const noSubstringFalsePositive = matchCharacterCardsInText(cards, ["bring Alice Evergreen"], {
    base: "1girl, silver hair",
  });
  assert.deepEqual(noSubstringFalsePositive.map((c) => c.id), ["other"]);

  // Unnamed follow-up edit falls back to identity/tag detection in the generated prompt.
  const followupHit = matchCharacterCardsInText(cards, ["make her smile warmer"], {
    base: "1girl, warm lighting",
    characters: ["1girl, silver hair, blue eyes, mage hat, warm smile"],
  });
  assert.deepEqual(followupHit.map((c) => c.id), ["other"]);
});

test("reconcileCharacterDirectorReferences replaces prior owned and legacy entries in place without doubling", () => {
  const manual: DirectorRefEntry = {
    image: "MANUAL_IMG",
    description: NAI_REF_STYLE,
    strength: 1.0,
    fidelity: 1.0,
    enabled: true,
  };
  const oldLegacyCardPic: DirectorRefEntry = {
    image: "CARD_FALLBACK_IMG",
    description: NAI_REF_CHARACTER,
    strength: 1.0,
    fidelity: 1.0,
    enabled: true,
  };
  const bobRef: DirectorRefEntry = {
    image: "BOB_IMG",
    description: NAI_REF_CHARACTER_MAIN_OUTFIT,
    strength: 1.0,
    fidelity: 1.0,
    enabled: true,
    source_character_id: "bob",
    source_ref_id: "r_bob",
    auto_attached: true,
  };
  const replacementAlice: DirectorRefEntry = {
    image: "NEW_ALICE_PR_IMG",
    description: NAI_REF_CHARACTER_MAIN_OUTFIT,
    strength: 1.25,
    fidelity: 1.0,
    enabled: true,
    source_character_id: "alice",
    source_ref_id: "r_alice_1",
    auto_attached: true,
  };

  // Alice's legacy untagged card picture sits at index 0 ahead of manual & bob.
  const initial = [oldLegacyCardPic, manual, bobRef];
  const res = reconcileCharacterDirectorReferences(initial, "alice", [replacementAlice], {
    legacyImages: new Set(["CARD_FALLBACK_IMG"]),
  });
  assert.equal(res.added.length, 1);
  assert.deepEqual(
    res.next.map((r) => ({ image: r.image, desc: r.description })),
    [
      { image: "NEW_ALICE_PR_IMG", desc: NAI_REF_CHARACTER_MAIN_OUTFIT },
      { image: "MANUAL_IMG", desc: NAI_REF_STYLE },
      { image: "BOB_IMG", desc: NAI_REF_CHARACTER_MAIN_OUTFIT },
    ],
  );

  // Re-attaching Alice's updated ref replaces NEW_ALICE_PR_IMG cleanly, never creating count=2.
  const replacementAlice2: DirectorRefEntry = {
    ...replacementAlice,
    image: "ALICE_V2_IMG",
    description: NAI_REF_CHARACTER,
  };
  const res2 = reconcileCharacterDirectorReferences(res.next, "alice", [replacementAlice2]);
  assert.equal(res2.next.length, 3);
  assert.equal(res2.next[0].image, "ALICE_V2_IMG");
  assert.equal(res2.next[0].description, NAI_REF_CHARACTER);

  // Duplicate against manual ref is skipped, and cap=2 skips overflow.
  const capped = reconcileCharacterDirectorReferences(
    [manual, bobRef],
    "alice",
    [
      { ...replacementAlice, image: "MANUAL_IMG" },
      { ...replacementAlice, image: "ALICE_3" },
    ],
    { max: 2 },
  );
  assert.equal(capped.duplicateCount, 1);
  assert.equal(capped.skippedFull, true);
  assert.equal(capped.next.length, 2);
});

test("removeCharacterDirectorReferences removes by character id, refId, and legacy image while sparing manual refs", () => {
  const manual: DirectorRefEntry = {
    image: "MANUAL_IMG",
    description: NAI_REF_STYLE,
    strength: 1,
    fidelity: 1,
  };
  const legacyUntagged: DirectorRefEntry = {
    image: "LEGACY_CARD_IMG",
    description: NAI_REF_CHARACTER,
    strength: 1,
    fidelity: 1,
  };
  const alice1: DirectorRefEntry = {
    image: "A1",
    description: NAI_REF_CHARACTER,
    strength: 1,
    fidelity: 1,
    source_character_id: "alice",
    source_ref_id: "ref1",
    auto_attached: true,
  };
  const alice2: DirectorRefEntry = {
    image: "A2",
    description: NAI_REF_OUTFIT,
    strength: 2,
    fidelity: 1,
    source_character_id: "alice",
    source_ref_id: "ref2",
    auto_attached: true,
  };

  const singleRemoved = removeCharacterDirectorReferences([manual, alice1, alice2], "alice", {
    refId: "ref1",
  });
  assert.equal(singleRemoved.removed.length, 1);
  assert.deepEqual(
    singleRemoved.next.map((r) => r.image),
    ["MANUAL_IMG", "A2"],
  );

  const allRemoved = removeCharacterDirectorReferences(
    [manual, legacyUntagged, alice1, alice2],
    "alice",
    { legacyImages: new Set(["LEGACY_CARD_IMG"]) },
  );
  assert.equal(allRemoved.removed.length, 3);
  assert.deepEqual(
    allRemoved.next.map((r) => r.image),
    ["MANUAL_IMG"],
  );
});

test("patchCharacterDirectorReference and pruneUnrelatedCharacterReferences keep live state aligned", () => {
  const manualStyle: DirectorRefEntry = {
    image: "MANUAL_STYLE",
    description: NAI_REF_STYLE,
    strength: 1,
    fidelity: 1,
  };
  const manualOutfit: DirectorRefEntry = {
    image: "MANUAL_OUTFIT",
    description: NAI_REF_OUTFIT,
    strength: 1,
    fidelity: 1,
  };
  const unlinkedChar: DirectorRefEntry = {
    image: "UNLINKED_CHAR",
    description: NAI_REF_CHARACTER,
    strength: 1,
    fidelity: 1,
  };
  const unlinkedCharStyle: DirectorRefEntry = {
    image: "UNLINKED_CHAR_STYLE",
    description: NAI_REF_CHARACTER_STYLE,
    strength: 1,
    fidelity: 1,
  };
  const manualCharRef: DirectorRefEntry = {
    image: "BOB_MANUAL",
    description: NAI_REF_CHARACTER,
    strength: 1,
    fidelity: 1,
    source_character_id: "bob",
    source_ref_id: "__card__",
    auto_attached: false,
  };
  const undefinedAutoCharRef: DirectorRefEntry = {
    image: "CAROL_RECONCILED",
    description: NAI_REF_CHARACTER,
    strength: 1,
    fidelity: 1,
    source_character_id: "carol",
    source_ref_id: "__card__",
  };
  const autoAlice: DirectorRefEntry = {
    image: "ALICE_AUTO",
    description: NAI_REF_CHARACTER,
    strength: 1,
    fidelity: 1,
    source_character_id: "alice",
    source_ref_id: "r1",
    auto_attached: true,
  };

  const patched = patchCharacterDirectorReference([manualStyle, autoAlice], "alice", "r1", {
    description: NAI_REF_CHARACTER_MAIN_OUTFIT,
    strength: 2.5,
  });
  assert.equal(patched.changed, true);
  assert.equal(patched.next[1].description, NAI_REF_CHARACTER_MAIN_OUTFIT);
  assert.equal(patched.next[1].strength, 2.5);

  const refs = [
    manualStyle,
    manualOutfit,
    unlinkedChar,
    unlinkedCharStyle,
    manualCharRef,
    undefinedAutoCharRef,
    patched.next[1],
  ];

  // Saved character PRs not in keepCharacterIds are pruned regardless of auto_attached,
  // while unlinked character refs stay by default.
  const prunedDefault = pruneUnrelatedCharacterReferences(refs, new Set(["alice"]));
  assert.deepEqual(
    prunedDefault.removed.map((r) => r.image),
    ["BOB_MANUAL", "CAROL_RECONCILED"],
  );
  assert.deepEqual(
    prunedDefault.next.map((r) => r.image),
    ["MANUAL_STYLE", "MANUAL_OUTFIT", "UNLINKED_CHAR", "UNLINKED_CHAR_STYLE", "ALICE_AUTO"],
  );

  // When pruneUnlinkedCharacterRefs is true, unlinked character/character&style entries
  // are removed too, while pure Style and Outfit unlinked refs still stay.
  const prunedWithUnlinked = pruneUnrelatedCharacterReferences(refs, new Set(), {
    pruneUnlinkedCharacterRefs: true,
  });
  assert.deepEqual(
    prunedWithUnlinked.removed.map((r) => r.image),
    ["UNLINKED_CHAR", "UNLINKED_CHAR_STYLE", "BOB_MANUAL", "CAROL_RECONCILED", "ALICE_AUTO"],
  );
  assert.deepEqual(
    prunedWithUnlinked.next.map((r) => r.image),
    ["MANUAL_STYLE", "MANUAL_OUTFIT"],
  );
});

test("describeActiveNovelAiDirectorReferences resolves character names, filters inactive/unsupported refs, and preserves indices", () => {
  const v5Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-5-full");
  const v45Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-4-5-full");
  assert.ok(v5Full);
  assert.ok(v45Full);

  const refs: DirectorRefEntry[] = [
    {
      image: "IMG_DISABLED",
      description: NAI_REF_CHARACTER,
      strength: 1,
      fidelity: 1,
      enabled: false,
      source_character_id: "alice",
    },
    {
      image: "IMG_ALICE_1",
      description: NAI_REF_CHARACTER_MAIN_OUTFIT,
      strength: 1,
      fidelity: 1,
      enabled: true,
      source_character_id: "alice",
    },
    {
      image: "IMG_ALICE_OUTFIT",
      description: NAI_REF_OUTFIT,
      strength: 1.5,
      fidelity: 1,
      source_character_id: "alice",
    },
    {
      image: "IMG_DELETED_CHAR",
      description: NAI_REF_CHARACTER,
      strength: 1,
      fidelity: 1,
      source_character_id: "missing_id",
    },
    {
      image: "IMG_MANUAL_STYLE",
      description: NAI_REF_STYLE,
      strength: 0.8,
      fidelity: 1,
    },
  ];
  const chars = [
    { id: "alice", name: "Alice" },
    { id: "bob", name: "Bob" },
  ];

  // V5 supports outfit refs -> 4 active items (disabled index 0 skipped), original indices kept.
  const v5Summary = describeActiveNovelAiDirectorReferences(v5Full, refs, false, chars);
  assert.equal(v5Summary.count, 4);
  assert.equal(v5Summary.anlas, 20);
  assert.deepEqual(
    v5Summary.items.map((item) => ({ index: item.index, name: item.characterName, base: item.baseType })),
    [
      { index: 1, name: "Alice", base: NAI_REF_CHARACTER },
      { index: 2, name: "Alice", base: NAI_REF_OUTFIT },
      { index: 3, name: null, base: NAI_REF_CHARACTER },
      { index: 4, name: null, base: NAI_REF_STYLE },
    ],
  );
  assert.deepEqual(v5Summary.characterIds, ["alice", "missing_id"]);
  assert.deepEqual(v5Summary.characterNames, ["Alice"]);

  // V5 infill does not support Precise Reference -> empty summary.
  const infillSummary = describeActiveNovelAiDirectorReferences(v5Full, refs, true, chars);
  assert.equal(infillSummary.count, 0);
  assert.equal(infillSummary.anlas, 0);

  // V4.5 skips NAI_REF_OUTFIT (index 2).
  const v45Summary = describeActiveNovelAiDirectorReferences(v45Full, refs, false, chars);
  assert.deepEqual(
    v45Summary.items.map((item) => item.index),
    [1, 3, 4],
  );
  assert.equal(v45Summary.anlas, 15);
});

test("formatActivePreciseRefTargets formats single, multi-slot character, and manual refs cleanly", () => {
  const modeLabel = (baseType: string): string => {
    if (baseType === NAI_REF_CHARACTER) return "Character";
    if (baseType === NAI_REF_OUTFIT) return "Outfit";
    if (baseType === NAI_REF_STYLE) return "Style";
    return baseType;
  };

  assert.deepEqual(
    formatActivePreciseRefTargets(
      [{ characterId: "alice", characterName: "Alice", baseType: NAI_REF_CHARACTER }],
      modeLabel,
    ),
    { short: "Alice", detailed: "Alice (Character)" },
  );

  assert.deepEqual(
    formatActivePreciseRefTargets(
      [
        { characterId: "alice", characterName: "Alice", baseType: NAI_REF_CHARACTER },
        { characterId: "alice", characterName: "Alice", baseType: NAI_REF_OUTFIT },
      ],
      modeLabel,
    ),
    { short: "Alice ×2", detailed: "Alice (Character, Outfit)" },
  );

  assert.deepEqual(
    formatActivePreciseRefTargets(
      [
        { characterId: "alice", characterName: "Alice", baseType: NAI_REF_CHARACTER },
        { characterId: null, characterName: null, baseType: NAI_REF_STYLE },
        { characterId: "missing", characterName: null, baseType: NAI_REF_STYLE },
      ],
      modeLabel,
    ),
    { short: "Alice, Style ×2", detailed: "Alice (Character), Style ×2" },
  );
});

test("computeDHashFromRgba, dHashHammingDistance, and matchDirectorRefCandidate match visual hashes across resolutions", () => {
  // Invalid grid returns null.
  assert.equal(computeDHashFromRgba([], 8, 8, 100, 100), null);

  // Build two synthetic 9x8 RGBA grids (horizontal gradient with 1 flipped bit).
  const rgbaA = new Uint8ClampedArray(9 * 8 * 4);
  const rgbaB = new Uint8ClampedArray(9 * 8 * 4);
  const rgbaDifferent = new Uint8ClampedArray(9 * 8 * 4);
  for (let y = 0; y < 8; y++) {
    for (let x = 0; x < 9; x++) {
      const idx = (y * 9 + x) * 4;
      const valA = ((y * 17 + x * 29) % 256);
      const valDiff = 255 - valA;
      rgbaA[idx] = valA;
      rgbaA[idx + 1] = valA;
      rgbaA[idx + 2] = valA;
      rgbaA[idx + 3] = 255;

      rgbaB[idx] = valA;
      rgbaB[idx + 1] = valA;
      rgbaB[idx + 2] = valA;
      rgbaB[idx + 3] = 255;

      rgbaDifferent[idx] = valDiff;
      rgbaDifferent[idx + 1] = valDiff;
      rgbaDifferent[idx + 2] = valDiff;
      rgbaDifferent[idx + 3] = 255;
    }
  }
  // Nudge one pixel cleanly to create a distance of 1-2 bits without altering overall gradient.
  rgbaB[0] = 255;
  rgbaB[1] = 255;
  rgbaB[2] = 255;

  const fpA = computeDHashFromRgba(rgbaA, 9, 8, 1024, 1536);
  const fpB = computeDHashFromRgba(rgbaB, 9, 8, 640, 960);
  const fpWrongAspect = computeDHashFromRgba(rgbaA, 9, 8, 1024, 1024);
  const fpDiff = computeDHashFromRgba(rgbaDifferent, 9, 8, 1024, 1536);
  assert.ok(fpA && fpB && fpWrongAspect && fpDiff);
  assert.equal(dHashHammingDistance(fpA, fpA), 0);
  assert.ok(dHashHammingDistance(fpA, fpB) <= 2);
  assert.ok(dHashHammingDistance(fpA, fpDiff) > 20);

  // Exact base64 match wins and prefers preferred candidate.
  const exactMatch = matchDirectorRefCandidate(
    { base64: "SAME_B64", fingerprint: fpA },
    [
      { characterId: "other", refId: "r_other", base64: "SAME_B64", preferred: false },
      { characterId: "pref", refId: "r_pref", base64: "SAME_B64", preferred: true },
    ],
  );
  assert.deepEqual(exactMatch, { characterId: "pref", refId: "r_pref" });

  // Visual match across different base64 & resolution succeeds within aspect/distance bounds.
  const visualMatch = matchDirectorRefCandidate(
    { base64: "ORIGINAL_1024_PNG", fingerprint: fpA },
    [
      { characterId: "diff", refId: "r_diff", base64: "DIFF_WEBP", fingerprint: fpDiff, preferred: true },
      { characterId: "wrong_aspect", refId: "r_wa", base64: "WA_WEBP", fingerprint: fpWrongAspect, preferred: true },
      { characterId: "alice", refId: "r_alice", base64: "SCALED_640_WEBP", fingerprint: fpB, preferred: true },
    ],
  );
  assert.deepEqual(visualMatch, { characterId: "alice", refId: "r_alice" });

  // Rejects when all candidates exceed distance or aspect diff.
  assert.equal(
    matchDirectorRefCandidate(
      { base64: "ORIGINAL", fingerprint: fpA },
      [
        { characterId: "diff", refId: "r1", fingerprint: fpDiff },
        { characterId: "wrong_aspect", refId: "r2", fingerprint: fpWrongAspect },
      ],
    ),
    null,
  );
});

test("detectSingleCharacterFromMetadata resolves unambiguous character and rejects ambiguous metadata", () => {
  const cards = [
    {
      id: "alice",
      name: "Alice",
      prompt: "1girl, silver hair, blue eyes, red ribbon, school uniform",
      parentId: null,
    },
    {
      id: "bob",
      name: "Bob",
      prompt: "1boy, short black hair, green eyes, scar, glasses, hoodie",
      parentId: null,
    },
  ];

  // Single character detected by tags returns that card.
  const tagHit = detectSingleCharacterFromMetadata(
    { positive_prompt: "1girl, silver hair, blue eyes, red ribbon, cafe background" },
    cards,
  );
  assert.equal(tagHit?.id, "alice");

  // Single short/CJK/name match in NAI character box JSON resolves cleanly.
  const boxHit = detectSingleCharacterFromMetadata(
    {
      Description: "outdoor park",
      mooshie_novelai_characters: JSON.stringify([{ prompt: "girl, Bob standing" }]),
    },
    cards,
  );
  assert.equal(boxHit?.id, "bob");

  // Two distinct characters present -> returns null (never guesses).
  const multiHit = detectSingleCharacterFromMetadata(
    {
      positive_prompt:
        "1girl, 1boy, silver hair, blue eyes, red ribbon, short black hair, green eyes, scar, glasses, hoodie",
    },
    cards,
  );
  assert.equal(multiHit, null);

  // Empty metadata -> returns null.
  assert.equal(detectSingleCharacterFromMetadata(null, cards), null);
});

test("reconcileCharacterDirectorReferences preserves live panel overrides when preserveOverrides is set", () => {
  const existing = [
    {
      image: "same-img",
      description: "outfit",
      strength: 2.5,
      fidelity: 0.7,
      enabled: false,
      source_character_id: "alice",
      source_ref_id: "ref-1",
      auto_attached: false,
    },
    {
      image: "other-img",
      description: "style",
      strength: 1.0,
      fidelity: 1.0,
      enabled: true,
    },
  ];
  const replacements = [
    {
      image: "same-img",
      description: "character_mainoutfit",
      strength: 1.0,
      fidelity: 1.0,
      enabled: true,
      source_character_id: "alice",
      source_ref_id: "ref-1",
      auto_attached: true,
    },
    {
      image: "new-img",
      description: "character",
      strength: 1.25,
      fidelity: 0.9,
      enabled: true,
      source_character_id: "alice",
      source_ref_id: "ref-2",
      auto_attached: true,
    },
  ];

  // With preserveOverrides: same-img keeps panel description/strength/fidelity/enabled/auto_attached:false,
  // while new-img uses its replacement values and other-img stays untouched.
  const preserved = reconcileCharacterDirectorReferences(existing, "alice", replacements, {
    preserveOverrides: true,
  });
  assert.equal(preserved.next.length, 3);
  assert.deepEqual(preserved.next[0], {
    image: "same-img",
    description: "outfit",
    strength: 2.5,
    fidelity: 0.7,
    enabled: false,
    source_character_id: "alice",
    source_ref_id: "ref-1",
    auto_attached: false,
  });
  assert.deepEqual(preserved.next[1], replacements[1]);
  assert.deepEqual(preserved.next[2], existing[1]);

  // Default behavior (preserveOverrides omitted) still replaces same-img with replacements[0].
  const overwritten = reconcileCharacterDirectorReferences(existing, "alice", replacements);
  assert.deepEqual(overwritten.next[0], replacements[0]);
});

test("resolveDirectorReferenceCharacterTargets and summarizeMultiCharPrPlan handle Auto, overrides, Global, Style, and <2 characters", () => {
  const v5Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-5-full");
  assert.ok(v5Full);

  const savedCards = [
    { id: "alice", name: "Alice", prompt: "1girl, blonde hair, green eyes", parentId: null },
    { id: "alice-swim", name: "Alice (swimsuit)", prompt: "1girl, blonde hair, bikini", parentId: "alice" },
    { id: "bob", name: "Bob", prompt: "1boy, black hair, red jacket", parentId: null },
  ];
  const characters = [
    { prompt: "1girl, Alice standing on the left", enabled: true },
    { prompt: "disabled slot", enabled: false },
    { prompt: "1boy, Bob standing on the right", enabled: true },
  ];
  const refs: DirectorRefEntry[] = [
    {
      image: "ALICE_AUTO_VARIANT",
      description: NAI_REF_CHARACTER,
      strength: 1,
      fidelity: 1,
      enabled: true,
      source_character_id: "alice-swim",
    },
    {
      image: "BOB_FORCED_GLOBAL",
      description: NAI_REF_CHARACTER_MAIN_OUTFIT,
      strength: 1,
      fidelity: 1,
      enabled: true,
      source_character_id: "bob",
      target_character_index: -1,
    },
    {
      image: "STYLE_WITH_EXPLICIT",
      description: NAI_REF_STYLE,
      strength: 1,
      fidelity: 1,
      enabled: true,
      source_character_id: "alice",
      target_character_index: 2,
    },
    {
      image: "EXPLICIT_BOB",
      description: NAI_REF_OUTFIT,
      strength: 1,
      fidelity: 1,
      enabled: true,
      target_character_index: 2,
    },
    {
      image: "TARGET_DISABLED",
      description: NAI_REF_CHARACTER,
      strength: 1,
      fidelity: 1,
      enabled: true,
      target_character_index: 1,
    },
  ];

  const targets = resolveDirectorReferenceCharacterTargets(refs, characters, savedCards);
  assert.deepEqual(targets, [0, null, null, 2, null]);

  const plan = summarizeMultiCharPrPlan(v5Full, refs, characters, savedCards, false, true);
  assert.equal(plan.active, true);
  assert.equal(plan.enabledCharacterCount, 2);
  assert.equal(plan.baseRefCount, 3);
  assert.deepEqual(plan.groups, [
    { characterIndex: 0, refCount: 1 },
    { characterIndex: 2, refCount: 1 },
  ]);

  // Fewer than 2 active characters disables isolation and keeps all active refs on base.
  const singleCharPlan = summarizeMultiCharPrPlan(
    v5Full,
    refs,
    [characters[0], characters[1]],
    savedCards,
    false,
    true,
  );
  assert.equal(singleCharPlan.active, false);
  assert.equal(singleCharPlan.enabledCharacterCount, 1);
  assert.equal(singleCharPlan.baseRefCount, 5);
  assert.deepEqual(singleCharPlan.groups, []);
});

test("combined sheet canvas selection, item geometry, layout, and override preservation match Rust", () => {
  const v5Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-5-full");
  assert.ok(v5Full);

  assert.deepEqual(chooseNovelAiSheetCanvas(1216, 832, true), [1216, 832]);
  assert.deepEqual(chooseNovelAiSheetCanvas(1216, 832, false), [1536, 1024]);
  assert.equal(
    Math.round(autoSheetScale(1200, 800, 2) * 1000),
    Math.round(0.85 * 1000),
  );
  assert.deepEqual(computeSheetItemRect(1200, 800, 500, 1000, 0.25, 0.5, 0.7), {
    left: 160,
    top: 120,
    width: 280,
    height: 560,
  });

  const chars = [
    { prompt: "1girl, blonde hair", enabled: true, center: { x: 0.2, y: 0.4 } },
    { prompt: "1boy, black hair", enabled: true, center: { x: 0.8, y: 0.6 } },
  ];
  const refs: DirectorRefEntry[] = [
    {
      image: "A",
      description: NAI_REF_CHARACTER,
      strength: 1,
      fidelity: 1,
      enabled: true,
      target_character_index: 0,
      sheet_x: 0.18,
      sheet_scale: 0.92,
    },
    {
      image: "B",
      description: NAI_REF_CHARACTER_MAIN_OUTFIT,
      strength: 1,
      fidelity: 1,
      enabled: true,
      target_character_index: 1,
    },
  ];

  const layoutNoCoords = resolveMultiCharSheetLayout(
    refs,
    [0, 1],
    chars,
    false,
    1216,
    832,
  );
  assert.equal(layoutNoCoords.length, 2);
  assert.equal(layoutNoCoords[0].x, 0.18);
  assert.equal(layoutNoCoords[0].y, 0.5);
  assert.equal(layoutNoCoords[0].scale, 0.92);
  assert.equal(layoutNoCoords[1].x, 0.75);
  assert.equal(layoutNoCoords[1].y, 0.5);

  const layoutCoords = resolveMultiCharSheetLayout(
    refs,
    [0, 1],
    chars,
    true,
    1216,
    832,
  );
  assert.equal(layoutCoords[1].x, 0.8);
  assert.equal(layoutCoords[1].y, 0.6);

  const sheetPlan = summarizeMultiCharPrPlan(v5Full, refs, chars, [], false, true, "sheet");
  assert.equal(sheetPlan.strategy, "sheet");
  assert.equal(sheetPlan.usesSheet, true);
  assert.equal(sheetPlan.usesPasses, false);

  const hybridPlan = summarizeMultiCharPrPlan(v5Full, refs, chars, [], false, true, "hybrid");
  assert.equal(hybridPlan.strategy, "hybrid");
  assert.equal(hybridPlan.usesSheet, true);
  assert.equal(hybridPlan.usesPasses, true);

  const passesPlan = summarizeMultiCharPrPlan(v5Full, refs, chars, [], false, true, "passes");
  assert.equal(passesPlan.strategy, "passes");
  assert.equal(passesPlan.usesSheet, false);
  assert.equal(passesPlan.usesPasses, true);

  const reconciled = reconcileCharacterDirectorReferences(
    [
      {
        image: "img-a",
        description: NAI_REF_CHARACTER,
        strength: 1,
        fidelity: 1,
        enabled: true,
        source_character_id: "alice",
        source_ref_id: "r1",
        target_character_index: 0,
        sheet_x: 0.3,
        sheet_y: 0.4,
        sheet_scale: 0.75,
      },
    ],
    "alice",
    [
      {
        image: "img-a",
        description: NAI_REF_CHARACTER,
        strength: 1,
        fidelity: 1,
        enabled: true,
        source_character_id: "alice",
        source_ref_id: "r1",
      },
    ],
    { preserveOverrides: true },
  );
  assert.equal(reconciled.next[0].sheet_x, 0.3);
  assert.equal(reconciled.next[0].sheet_y, 0.4);
  assert.equal(reconciled.next[0].sheet_scale, 0.75);
});

test("sanitizeCharacterExportSlug and characterImageExportFilename format safe PNG names", () => {
  assert.equal(sanitizeCharacterExportSlug("Yue (Casual)"), "yue-casual");
  assert.equal(sanitizeCharacterExportSlug("  雪 / Yukino:Alt?  "), "雪-yukino-alt");
  assert.equal(sanitizeCharacterExportSlug("../.."), "character");
  assert.equal(sanitizeCharacterExportSlug("   "), "character");

  assert.equal(
    characterImageExportFilename({ name: "Yue", kind: "portrait" }),
    "yue-portrait.png",
  );
  assert.equal(
    characterImageExportFilename({ name: "Yue (Summer)", kind: "sheet" }),
    "yue-summer-sheet.png",
  );
  assert.equal(
    characterImageExportFilename({ name: "Yue", kind: "reference" }),
    "yue-reference.png",
  );
  assert.equal(
    characterImageExportFilename({ name: "Yue", kind: "reference", index: 2 }),
    "yue-reference-2.png",
  );
  assert.equal(
    characterImageExportFilename({
      name: null,
      fallbackPrefix: "precise",
      kind: "reference",
      index: 1,
    }),
    "precise-reference-1.png",
  );
});

test("PNG byte decoding and gallery filename sanitization validate inputs safely", () => {
  const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00]);
  assert.equal(isPngMagicBytes(pngBytes), true);
  assert.equal(isPngMagicBytes([0x52, 0x49, 0x46, 0x46, 0x00, 0x00, 0x00, 0x00]), false);

  const b64 = Buffer.from(pngBytes).toString("base64");
  const decoded = decodeBareBase64Bytes(b64);
  assert.ok(decoded);
  assert.equal(isPngMagicBytes(decoded), true);
  assert.equal(decodeBareBase64Bytes("not!valid!base64"), null);
  assert.equal(decodeBareBase64Bytes("   "), null);

  const pngDataUrl = `data:image/png;base64,${b64}`;
  const decodedDataUrl = decodeBase64PngDataUrl(pngDataUrl);
  assert.ok(decodedDataUrl);
  assert.deepEqual(Array.from(decodedDataUrl), Array.from(pngBytes));
  assert.equal(decodeBase64PngDataUrl("data:image/webp;base64,UklGRg=="), null);
  assert.equal(decodeBase64PngDataUrl("data:image/png;base64,AAAA"), null);

  assert.equal(sanitizeGalleryFilename("mooshie_001.png"), "mooshie_001.png");
  const longToken = `lf_${"ab".repeat(300)}`;
  assert.equal(sanitizeGalleryFilename(longToken), longToken);
  assert.equal(sanitizeGalleryFilename("../secret.png"), undefined);
  assert.equal(sanitizeGalleryFilename("dir/file.png"), undefined);
  assert.equal(sanitizeGalleryFilename("dir\\file.png"), undefined);
  assert.equal(sanitizeGalleryFilename("bad\0.png"), undefined);
  assert.equal(sanitizeGalleryFilename(""), undefined);
  assert.equal(sanitizeGalleryFilename(42), undefined);
});

test("effectiveCharacterPreciseReferences preserves thumbnailGalleryFilename only when set", () => {
  const withGallery = effectiveCharacterPreciseReferences({
    thumbnail: "data:image/webp;base64,thumb",
    reference: "data:image/webp;base64,ref",
    thumbnailGalleryFilename: "portrait_001.png",
  });
  assert.equal(withGallery.length, 1);
  assert.equal(withGallery[0].galleryFilename, "portrait_001.png");

  const withoutGallery = effectiveCharacterPreciseReferences({
    thumbnail: "data:image/webp;base64,thumb",
    reference: "data:image/webp;base64,ref",
  });
  assert.equal(withoutGallery.length, 1);
  assert.equal("galleryFilename" in withoutGallery[0], false);
});

test("outputCharacterSlotCapacity and matchCharacterCardsInText handle swaps, removals, no humans, and multi-char scenes", () => {
  assert.equal(outputCharacterSlotCapacity({ base: "landscape, sunset, no humans" }), 0);
  assert.equal(outputCharacterSlotCapacity({ base: "1girl, solo, cafe" }), 1);
  assert.equal(outputCharacterSlotCapacity({ base: "solo, blue sky" }), 1);
  assert.equal(
    outputCharacterSlotCapacity({ base: "1girl, 1boy, park", characters: ["a", "b"] }),
    2,
  );
  assert.equal(outputCharacterSlotCapacity({ base: "2girls, street", characters: ["only one box"] }), 2);
  assert.equal(outputCharacterSlotCapacity({ base: "6+girls, crowd, festival" }), null);
  assert.equal(outputCharacterSlotCapacity({ base: "a peaceful cafe interior" }), null);

  const cards = [
    {
      id: "julie",
      name: "Julie",
      prompt: "1girl, blonde hair, green eyes, ribbon",
      parentId: null,
    },
    {
      id: "julie-swim",
      name: "Julie (swimsuit)",
      prompt: "1girl, blonde hair, green eyes, striped bikini",
      parentId: "julie",
    },
    {
      id: "rin",
      name: "Rin",
      prompt: "1girl, short black hair, red scarf, yellow eyes",
      parentId: null,
    },
    {
      id: "sakura",
      name: "桜",
      prompt: "1girl, pink kimono, fox ears",
      parentId: null,
    },
    {
      id: "alice",
      name: "Alice Evergreen",
      prompt: "1girl, silver hair, blue eyes, mage hat, wand",
      parentId: null,
    },
    {
      id: "bob",
      name: "Bob",
      prompt: "1boy, short brown hair, amber eyes, leather jacket",
      parentId: null,
    },
  ];

  // Cross-gender and same-gender replacements drop the removed character.
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["replace Alice Evergreen with Bob"], {
      base: "1boy, street",
      characters: ["1boy, short brown hair, amber eyes, leather jacket"],
    }).map((c) => c.id),
    ["bob"],
  );
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["replace Julie with Rin"], {
      base: "1girl, cafe",
      characters: ["1girl, short black hair, yellow eyes"],
    }).map((c) => c.id),
    ["rin"],
  );
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["swap Julie out for 桜"], {
      base: "1girl, shrine",
      characters: ["1girl, pink kimono, fox ears"],
    }).map((c) => c.id),
    ["sakura"],
  );
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["change Julie to Rin"], {
      base: "1girl, park",
      characters: ["1girl, short black hair, yellow eyes"],
    }).map((c) => c.id),
    ["rin"],
  );
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["change Julie to a generic girl with purple hair"], {
      base: "1girl, purple hair, street",
      characters: ["1girl, purple hair, hoodie"],
    }).map((c) => c.id),
    [],
  );

  // Explicit removal phrasing drops the excluded character.
  for (const req of ["remove Julie", "without Julie", "Rin instead of Julie", "Julie -> Rin"]) {
    const expected = req === "Rin instead of Julie" || req === "Julie -> Rin" ? ["rin"] : [];
    assert.deepEqual(
      matchCharacterCardsInText(cards, [req], {
        base: "1girl, portrait",
      }).map((c) => c.id),
      expected,
      `failed on request: ${req}`,
    );
  }

  // Possessive edit keeps the character, and outfit-change requests match the swimsuit variant.
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["replace Julie's dress with a swimsuit"], {
      base: "1girl, beach",
      characters: ["1girl, blonde hair, green eyes, striped bikini"],
    }).map((c) => c.id),
    ["julie-swim"],
  );
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["change Julie to a swimsuit"], {
      base: "1girl, beach",
      characters: ["1girl, blonde hair, green eyes, striped bikini"],
    }).map((c) => c.id),
    ["julie-swim"],
  );

  // Replacing a variant with the base card drops the excluded qualifier.
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["replace Julie (swimsuit) with Julie"], {
      base: "1girl, cafe",
      characters: ["1girl, blue eyes"],
    }).map((c) => c.id),
    ["julie"],
  );

  // Non-English swap when output slots are already filled by confirmed characters drops stale request mention.
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["Julieは消してRinにして"], {
      base: "1girl, cafe",
      characters: ["1girl, short black hair, yellow eyes, red scarf"],
    }).map((c) => c.id),
    ["rin"],
  );

  // Scenery / no humans output drops all character matches even if request mentions one.
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["Draw Julie in a cafe"], {
      base: "landscape, sunset, no humans",
    }).map((c) => c.id),
    [],
  );

  // Multi-character prompt with room for a second OC keeps both characters when only one matched tags.
  assert.deepEqual(
    matchCharacterCardsInText(cards, ["Draw Julie and Rin together"], {
      base: "2girls, street",
      characters: ["1girl, blonde hair, green eyes, ribbon", "1girl, smiling"],
    }).map((c) => c.id),
    ["julie", "rin"],
  );
});

test("stitched_temporary PR entries are always pruned and summarized with joined labels", () => {
  const manualStyle: DirectorRefEntry = {
    image: "STYLE_IMG",
    description: NAI_REF_STYLE,
    strength: 1,
    fidelity: 1,
  };
  const stitchedTemp: DirectorRefEntry = {
    image: "STITCHED_IMG",
    description: NAI_REF_CHARACTER,
    strength: 1,
    fidelity: 1,
    enabled: true,
    auto_attached: true,
    stitched_temporary: true,
    stitched_character_ids: ["alice", "bob"],
    stitched_character_labels: ["Alice", "Bob"],
  };

  // Even with a kept character ID and pruneUnlinkedCharacterRefs=false, temporary stitched PRs are pruned.
  const pruned = pruneUnrelatedCharacterReferences([manualStyle, stitchedTemp], new Set(["alice"]), {
    pruneUnlinkedCharacterRefs: false,
  });
  assert.deepEqual(
    pruned.removed.map((r) => r.image),
    ["STITCHED_IMG"],
  );
  assert.deepEqual(
    pruned.next.map((r) => r.image),
    ["STYLE_IMG"],
  );

  // Summary and target formatting display "Alice + Bob" and include bound character IDs.
  const v5Full = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-5-full");
  assert.ok(v5Full);
  const summary = describeActiveNovelAiDirectorReferences(
    v5Full,
    [stitchedTemp, manualStyle],
    false,
    [
      { id: "alice", name: "Alice" },
      { id: "bob", name: "Bob" },
    ],
  );
  assert.equal(summary.count, 2);
  assert.equal(summary.items[0].stitchedTemporary, true);
  assert.equal(summary.items[0].characterName, "Alice + Bob");
  assert.deepEqual(summary.characterIds, ["alice", "bob"]);

  const formatted = formatActivePreciseRefTargets(summary.items, (baseType) =>
    baseType === NAI_REF_STYLE ? "Style" : "Character",
  );
  assert.deepEqual(formatted, {
    short: "Alice + Bob, Style",
    detailed: "Alice + Bob (Character), Style",
  });
});
