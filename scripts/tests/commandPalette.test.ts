import test from "node:test";
import assert from "node:assert/strict";
import {
  buildPaletteItems,
  filterPaletteItems,
  groupPaletteItems,
  scoreFuzzyMatch,
} from "../../src/lib/utils/commandPalette.js";

const SAMPLE_ITEMS = buildPaletteItems({
  pages: [
    { id: "generate", label: "Generate", keywords: "txt2img create", active: true },
    { id: "gallery", label: "Gallery", keywords: "images outputs browse" },
    { id: "settings", label: "Settings", keywords: "preferences config" },
  ],
  models: [
    {
      key: "cp:illustriousXL.safetensors",
      label: "illustriousXL",
      subtitle: "Checkpoint",
      badge: "SDXL",
    },
    {
      key: "novelai:nai-diffusion-4-5-full",
      label: "NovelAI Diffusion V4.5 Full",
      subtitle: "NovelAI",
    },
  ],
  characters: [{ id: "char_1", label: "Aki", subtitle: "Character", badge: "Anima" }],
  styles: [{ id: "style_1", label: "Warm Watercolor", subtitle: "Artist style" }],
  chunks: [{ id: "chunk_1", label: "Night Lighting", subtitle: "Prompt chunk" }],
  profiles: [{ id: "prof_1", label: "Anime Fast", subtitle: "Profile" }],
  actions: [
    {
      id: "generate",
      kind: "action_generate",
      label: "Generate Image",
      shortcut: "Ctrl+Enter",
    },
    {
      id: "image_map",
      kind: "action_open_image_map",
      label: "Open Semantic Image Map",
      keywords: "clip embeddings map",
    },
  ],
});

test("buildPaletteItems populates all four groups in canonical order", () => {
  const groups = groupPaletteItems(SAMPLE_ITEMS);
  assert.deepEqual(
    groups.map((g) => g.group),
    ["navigate", "model", "library", "action"],
  );
  assert.equal(groups[0].items.length, 3);
  assert.equal(groups[1].items.length, 2);
  assert.equal(groups[2].items.length, 4);
  assert.equal(groups[3].items.length, 2);
});

test("scoreFuzzyMatch ranks prefix matches higher than loose subsequence matches", () => {
  const prefixScore = scoreFuzzyMatch("gal", { label: "Gallery" });
  const subseqScore = scoreFuzzyMatch("gal", { label: "Generate All Layouts" });
  assert.ok(prefixScore !== null && subseqScore !== null);
  assert.ok(prefixScore > subseqScore);

  assert.equal(scoreFuzzyMatch("zzzz", { label: "Gallery" }), null);
});

test("filterPaletteItems supports multi-term fuzzy and keyword queries", () => {
  const sim = filterPaletteItems(SAMPLE_ITEMS, "semantic map");
  assert.equal(sim.length, 1);
  assert.equal(sim[0].id, "act:image_map");

  const empty = filterPaletteItems(SAMPLE_ITEMS, "   ");
  assert.equal(empty.length, SAMPLE_ITEMS.length);

  const nai = filterPaletteItems(SAMPLE_ITEMS, "nai 4.5");
  assert.equal(nai.length, 1);
  assert.equal(nai[0].kind, "switch_model");
  assert.equal(nai[0].payload, "novelai:nai-diffusion-4-5-full");
});
