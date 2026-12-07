import assert from "node:assert/strict";
import test from "node:test";

import {
  MODEL_CATEGORY_PALETTE,
  categoryContrastText,
  contrastRatio,
  filterLoraAutocomplete,
  findLoraAutocompleteContext,
  formatLoraInsertion,
  matchesModelCategoryFilter,
  modelCategoryKey,
  modelManagerTabToKind,
  parseCategoryQuery,
  sanitizeModelCategoriesState,
  type ModelCategoryTag,
} from "../../src/lib/utils/modelCategorySearch.ts";
import { mergeUserPrefs } from "../../src/lib/utils/prefsMerge.ts";

const CATEGORIES: ModelCategoryTag[] = [
  { id: "c_anime", name: "Anime", color: "#4f46e5" },
  { id: "c_char", name: "Character Style", color: "#f97316" },
  { id: "c_char_base", name: "Character", color: "#22c55e" },
  { id: "c_realism", name: "Photorealistic", color: "#0ea5e9" },
];

test("modelCategoryKey normalizes Windows separators and prefixes kind", () => {
  assert.equal(
    modelCategoryKey("checkpoint", "sdxl\\anime\\model_v1.safetensors"),
    "checkpoint:sdxl/anime/model_v1.safetensors",
  );
  assert.equal(
    modelCategoryKey("diffusion", "flux/krea.safetensors"),
    "diffusion:flux/krea.safetensors",
  );
  assert.equal(
    modelCategoryKey("lora", "styles\\painterly.safetensors"),
    "lora:styles/painterly.safetensors",
  );
  assert.equal(modelManagerTabToKind("checkpoints"), "checkpoint");
  assert.equal(modelManagerTabToKind("diffusion_models"), "diffusion");
  assert.equal(modelManagerTabToKind("loras"), "lora");
  assert.equal(modelManagerTabToKind("vae"), null);
});

test("10-color palette colors all achieve WCAG AA contrast via categoryContrastText", () => {
  assert.equal(MODEL_CATEGORY_PALETTE.length, 10);
  const contrastTexts = new Set<string>();
  for (const hex of MODEL_CATEGORY_PALETTE) {
    assert.match(hex, /^#[0-9a-fA-F]{6}$/);
    const fg = categoryContrastText(hex);
    contrastTexts.add(fg);
    const ratio = contrastRatio(hex, fg);
    assert.ok(ratio >= 4.5, `Expected WCAG AA >= 4.5 for ${hex} on ${fg}, got ${ratio.toFixed(2)}`);
  }
  assert.equal(contrastTexts.size, 2, "Palette should cover both dark and light pill contrast text");
});

test("parseCategoryQuery handles @slug, @\"multi word\", exact vs prefix, embedded @, and unknown tokens", () => {
  assert.deepEqual(parseCategoryQuery("@anime girl", CATEGORIES), {
    matchedCategoryIds: ["c_anime"],
    remainingQuery: "girl",
    unknownTokens: [],
  });

  assert.deepEqual(parseCategoryQuery('@"character style" portrait', CATEGORIES), {
    matchedCategoryIds: ["c_char"],
    remainingQuery: "portrait",
    unknownTokens: [],
  });

  // Exact match ("Character") beats prefix-first ("Character Style")
  assert.deepEqual(parseCategoryQuery("@character", CATEGORIES), {
    matchedCategoryIds: ["c_char_base"],
    remainingQuery: "",
    unknownTokens: [],
  });

  // Slug exact & prefix match
  assert.deepEqual(parseCategoryQuery("@character_style @photo", CATEGORIES), {
    matchedCategoryIds: ["c_char", "c_realism"],
    remainingQuery: "",
    unknownTokens: [],
  });

  // Embedded @ stays literal text; trailing bare @ does not trigger unknown
  assert.deepEqual(parseCategoryQuery("v2@fp8 @", CATEGORIES), {
    matchedCategoryIds: [],
    remainingQuery: "v2@fp8",
    unknownTokens: [],
  });

  // Unknown @token is recorded
  assert.deepEqual(parseCategoryQuery("@nonexistent girl", CATEGORIES), {
    matchedCategoryIds: [],
    remainingQuery: "girl",
    unknownTokens: ["nonexistent"],
  });
});

test("matchesModelCategoryFilter combines active category pills, @category tokens, and remaining query", () => {
  const assignments = {
    "checkpoint:a.safetensors": ["c_anime", "c_char"],
    "checkpoint:b.safetensors": ["c_anime"],
    "checkpoint:c.safetensors": ["c_realism"],
  };

  const parsedBoth = parseCategoryQuery("@anime model_a", CATEGORIES);
  assert.equal(
    matchesModelCategoryFilter(
      "checkpoint:a.safetensors",
      assignments,
      ["c_char"],
      parsedBoth,
      ["Model_A", "checkpoint:a.safetensors"],
    ),
    true,
  );
  assert.equal(
    matchesModelCategoryFilter(
      "checkpoint:b.safetensors",
      assignments,
      ["c_char"],
      parsedBoth,
      ["Model_B", "checkpoint:b.safetensors"],
    ),
    false,
  );

  // Unknown @token rejects matches
  const parsedUnknown = parseCategoryQuery("@missing", CATEGORIES);
  assert.equal(
    matchesModelCategoryFilter("checkpoint:a.safetensors", assignments, [], parsedUnknown, ["a"]),
    false,
  );

  // Uncategorized filter only matches items with zero valid assignments
  assert.equal(
    matchesModelCategoryFilter(
      "checkpoint:d.safetensors",
      assignments,
      [],
      parseCategoryQuery("", CATEGORIES),
      ["d"],
      { uncategorizedOnly: true },
    ),
    true,
  );
  assert.equal(
    matchesModelCategoryFilter(
      "checkpoint:b.safetensors",
      assignments,
      [],
      parseCategoryQuery("", CATEGORIES),
      ["b"],
      { uncategorizedOnly: true },
    ),
    false,
  );
});

test("<lora: autocomplete helpers detect context, preserve weights, and filter by @category or category name", () => {
  const text1 = "1girl, <lora:@anime paint";
  const ctx1 = findLoraAutocompleteContext(text1, text1.length);
  assert.deepEqual(ctx1, {
    query: "@anime paint",
    replaceStart: 7,
    replaceEnd: text1.length,
    hasTrailingWeight: false,
  });
  assert.equal(formatLoraInsertion("styles/painter.safetensors", false), "<lora:styles/painter.safetensors:1>");

  // Editing an existing <lora:name:0.8> before the weight colon preserves :0.8>
  const text2 = "1girl, <lora:sty:0.8>";
  const ctx2 = findLoraAutocompleteContext(text2, 16);
  assert.deepEqual(ctx2, {
    query: "sty",
    replaceStart: 7,
    replaceEnd: 16,
    hasTrailingWeight: true,
  });
  assert.equal(formatLoraInsertion("style.safetensors", true), "<lora:style.safetensors");

  // Caret in weight part returns null
  assert.equal(findLoraAutocompleteContext(text2, 19), null);
  // Emoticon escape :<lora: is ignored
  assert.equal(findLoraAutocompleteContext("happy :<lora:foo", 16), null);

  const loras = [
    "styles/painter.safetensors",
    "characters/alice.safetensors",
    "misc/detailer.safetensors",
  ];
  const assignments = {
    "lora:styles/painter.safetensors": ["c_anime"],
    "lora:characters/alice.safetensors": ["c_char_base"],
  };

  // Filter via @category
  const byAt = filterLoraAutocomplete(loras, "@anime", CATEGORIES, assignments);
  assert.deepEqual(
    byAt.map((m) => m.name),
    ["styles/painter.safetensors"],
  );
  assert.deepEqual(
    byAt[0].categories.map((c) => c.id),
    ["c_anime"],
  );

  // Filter via plain category name ("Character")
  const byCategoryName = filterLoraAutocomplete(loras, "character", CATEGORIES, assignments);
  assert.deepEqual(
    byCategoryName.map((m) => m.name),
    ["characters/alice.safetensors"],
  );

  // Filter via active pill
  const byPill = filterLoraAutocomplete(loras, "", CATEGORIES, assignments, ["c_anime"]);
  assert.deepEqual(
    byPill.map((m) => m.name),
    ["styles/painter.safetensors"],
  );
});

test("sanitizeModelCategoriesState and mergeUserPrefs handle model_categories cleanly", () => {
  const sanitized = sanitizeModelCategoriesState({
    categories: [
      { id: "a", name: "  Anime ", color: "#4f46e5" },
      { id: "", name: "Bad", color: "#fff" },
    ],
    assignments: {
      "checkpoint:foo\\bar.safetensors": ["a", "missing", "a"],
      "lora:empty.safetensors": ["missing"],
    },
  });
  assert.deepEqual(sanitized, {
    categories: [{ id: "a", name: "Anime", color: "#4f46e5" }],
    assignments: { "checkpoint:foo/bar.safetensors": ["a"] },
  });

  const merged = mergeUserPrefs(
    {
      model_categories: {
        categories: [{ id: "p1", name: "Anime", color: "#4f46e5" }],
        assignments: { "checkpoint:m1.safetensors": ["p1"] },
      },
    },
    {
      model_categories: {
        categories: [
          { id: "s1", name: "anime", color: "#dc2626" },
          { id: "s2", name: "Realistic", color: "#22c55e" },
        ],
        assignments: {
          "checkpoint:m1.safetensors": ["s2"],
          "lora:l1.safetensors": ["s1"],
        },
      },
    },
  );
  assert.deepEqual(merged.model_categories, {
    categories: [
      { id: "p1", name: "Anime", color: "#4f46e5" },
      { id: "s2", name: "Realistic", color: "#22c55e" },
    ],
    assignments: {
      "checkpoint:m1.safetensors": ["p1", "s2"],
      "lora:l1.safetensors": ["p1"],
    },
  });
});
