import assert from "node:assert/strict";
import test from "node:test";
import type { InterrogationResult } from "../../src/lib/types/index.js";
import {
  DEFAULT_CATEGORY_THRESHOLDS,
  DEFAULT_TAGGER_SETTINGS,
  buildFormattedTagString,
  buildProcessedTags,
  formatTagName,
  formatTagWithScore,
  normalizeTagName,
  parseTagList,
  resolveThresholdsOnModelChange,
} from "../../src/lib/utils/taggerFormat.ts";

function sampleResult(overrides: Partial<InterrogationResult> = {}): InterrogationResult {
  return {
    general_tags: [
      { name: "1girl", confidence: 0.96 },
      { name: "blue_eyes", confidence: 0.72 },
      { name: "blue_skin", confidence: 0.6 },
      { name: "colored_skin", confidence: 0.9 },
      { name: "faint_detail", confidence: 0.2 },
    ],
    character_tags: [
      { name: "hatsune_miku", confidence: 0.91 },
      { name: "weak_char", confidence: 0.4 },
    ],
    copyright_tags: [{ name: "vocaloid", confidence: 0.8 }],
    artist_tags: [{ name: "sample_artist", confidence: 0.5 }],
    meta_tags: [{ name: "highres", confidence: 0.65 }],
    rating_tags: [
      { name: "general", confidence: 0.88 },
      { name: "sensitive", confidence: 0.12 },
    ],
    all_tags_string: "",
    ...overrides,
  };
}

test("normalizeTagName trims, lowercases, and converts spaces to underscores", () => {
  assert.equal(normalizeTagName("  Blue Eyes "), "blue_eyes");
  assert.equal(normalizeTagName("hatsune_miku"), "hatsune_miku");
});

test("parseTagList splits CSV and deduplicates case/underscore variants", () => {
  assert.deepEqual(parseTagList(undefined), []);
  assert.deepEqual(
    parseTagList(" 1girl, Blue Eyes , blue_eyes,  , SOLO "),
    ["1girl", "Blue Eyes", "SOLO"],
  );
});

test("formatTagName handles underscores, paren escaping, and booru mode", () => {
  assert.equal(
    formatTagName("miku_(vocaloid)", {
      booruFormat: false,
      removeUnderscores: true,
      useEscape: false,
    }),
    "miku (vocaloid)",
  );
  assert.equal(
    formatTagName("miku_(vocaloid)", {
      booruFormat: false,
      removeUnderscores: true,
      useEscape: true,
    }),
    "miku \\(vocaloid\\)",
  );
  assert.equal(
    formatTagName("miku (vocaloid)", {
      booruFormat: true,
      removeUnderscores: true,
      useEscape: true,
    }),
    "miku_(vocaloid)",
  );
});

test("formatTagWithScore appends rounded confidence unless booru mode is enabled", () => {
  assert.equal(
    formatTagWithScore("blue_eyes", 0.724, {
      booruFormat: false,
      removeUnderscores: true,
      useEscape: false,
      includeRanks: true,
    }),
    "(blue eyes:0.72)",
  );
  assert.equal(
    formatTagWithScore("blue_eyes", 0.724, {
      booruFormat: true,
      removeUnderscores: true,
      useEscape: false,
      includeRanks: true,
    }),
    "blue_eyes",
  );
});

test("buildProcessedTags enforces category thresholds, skin filter, whitelist/blacklist, and exclusions", () => {
  assert.deepEqual(buildProcessedTags(null, DEFAULT_TAGGER_SETTINGS), []);

  const processed = buildProcessedTags(
    sampleResult(),
    {
      ...DEFAULT_TAGGER_SETTINGS,
      whitelist: "1girl, custom_tag, banned_tag",
      blacklist: "vocaloid, banned tag",
    },
    new Set(["sample artist"]),
  );

  // Whitelist tags prepended in order, deduplicating 1girl and respecting blacklist.
  assert.equal(processed[0]?.name, "1girl");
  assert.equal(processed[0]?.whitelisted, true);
  assert.equal(processed[1]?.name, "custom_tag");
  assert.equal(processed[1]?.whitelisted, true);

  const names = processed.map((t) => t.name);
  assert.ok(names.includes("hatsune_miku"));
  assert.ok(names.includes("colored_skin"), "colored_skin >= 0.85 should survive");
  assert.ok(names.includes("highres"));
  assert.ok(!names.includes("blue_skin"), "blue_skin < 0.85 filtered by default");
  assert.ok(!names.includes("weak_char"), "below character 0.85 threshold");
  assert.ok(!names.includes("faint_detail"), "below general 0.35 threshold");
  assert.ok(!names.includes("vocaloid"), "blacklisted tag removed");
  assert.ok(!names.includes("banned_tag"), "blacklist overrides whitelist");
  assert.ok(!names.includes("sample_artist"), "excludedSet removes normalized match");
  assert.ok(!names.includes("general"), "rating tags omitted when rating threshold is 0");
});

test("buildProcessedTags supports rating threshold, disabled skin filter, maxTags, and deterministic shuffle", () => {
  const withRatings = buildProcessedTags(sampleResult(), {
    ...DEFAULT_TAGGER_SETTINGS,
    thresholds: { ...DEFAULT_CATEGORY_THRESHOLDS, rating: 0.5 },
    filterLowConfSkinTags: false,
  });
  const names = withRatings.map((t) => t.name);
  assert.ok(names.includes("blue_skin"));
  assert.ok(names.includes("general"));
  assert.ok(!names.includes("sensitive"));

  // Deterministic RNG keeps whitelisted item first and caps to maxTags.
  const fixedRand = () => 0.25;
  const shuffled = buildProcessedTags(
    sampleResult(),
    {
      ...DEFAULT_TAGGER_SETTINGS,
      whitelist: "pinned_tag",
      randomize: true,
      maxTags: 3,
    },
    new Set(),
    fixedRand,
  );
  assert.equal(shuffled.length, 3);
  assert.equal(shuffled[0]?.name, "pinned_tag");
  assert.equal(shuffled[0]?.whitelisted, true);
});

test("buildFormattedTagString formats standard and booru strings properly", () => {
  const tags = [
    { name: "pinned_tag", confidence: 1.0, category: "general" as const, whitelisted: true },
    { name: "blue_eyes", confidence: 0.72, category: "general" as const },
    { name: "general", confidence: 0.88, category: "rating" as const },
  ];

  assert.equal(
    buildFormattedTagString(tags, {
      booruFormat: false,
      removeUnderscores: true,
      useEscape: false,
      includeRanks: true,
    }),
    "pinned tag, (blue eyes:0.72), (general:0.88)",
  );

  assert.equal(
    buildFormattedTagString(tags, {
      booruFormat: true,
      removeUnderscores: true,
      useEscape: false,
      includeRanks: true,
    }),
    "pinned_tag blue_eyes",
  );
});

test("resolveThresholdsOnModelChange respects keepThresholds flag", () => {
  const modelDefaults = {
    general: 0.25,
    character: 0.75,
    copyright: 0.4,
    artist: 0.4,
    meta: 0.3,
    rating: 0.5,
  };
  const custom = { ...DEFAULT_CATEGORY_THRESHOLDS, general: 0.55 };

  const kept = resolveThresholdsOnModelChange({ default_thresholds: modelDefaults }, custom, true);
  assert.deepEqual(kept, custom);

  const reset = resolveThresholdsOnModelChange({ default_thresholds: modelDefaults }, custom, false);
  assert.deepEqual(reset, modelDefaults);

  const missingModel = resolveThresholdsOnModelChange(undefined, custom, false);
  assert.deepEqual(missingModel, custom);
});
