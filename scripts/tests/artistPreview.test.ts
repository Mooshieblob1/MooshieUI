import assert from "node:assert/strict";
import test from "node:test";
import {
  ARTIST_PREVIEW_RECIPE,
  NOVELAI_ARTIST_PREVIEW_RECIPE,
  artistPreviewTooltip,
  formatNovelAiArtistPreviewTag,
  novelAiArtistPreviewPrompt,
  resolveArtistPreviewBackend,
} from "../../src/lib/artist-gallery/previewRecipe.ts";
import { OPUS_FREE_PIXELS, OPUS_FREE_STEPS } from "../../src/lib/utils/novelaiCost.ts";
import {
  NAI_EFFORT_HIGH,
  NAI_EFFORT_MEDIUM,
  NOVELAI_DIMENSION_STEP,
  NOVELAI_MEDIUM_EFFORT,
  NOVELAI_MODELS,
} from "../../src/lib/utils/novelaiModels.ts";

const MISSING_ANIMA = [
  ARTIST_PREVIEW_RECIPE.unet,
  ARTIST_PREVIEW_RECIPE.textEncoder,
  ARTIST_PREVIEW_RECIPE.vae,
];

const V5_FULL = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-5-full")!;
const V45_FULL = NOVELAI_MODELS.find((m) => m.id === "nai-diffusion-4-5-full")!;

test("formatNovelAiArtistPreviewTag strips sigil, unescapes punctuation, and turns underscores into spaces", () => {
  assert.equal(formatNovelAiArtistPreviewTag("@shirow_masamune"), "shirow masamune");
  assert.equal(formatNovelAiArtistPreviewTag("@shirow_\\(mha03133\\)"), "shirow (mha03133)");
  assert.equal(formatNovelAiArtistPreviewTag("neverland\\+"), "neverland+");
  assert.equal(formatNovelAiArtistPreviewTag("  @@artist_\\(x\\)  "), "artist (x)");
});

test("novelAiArtistPreviewPrompt formats both variants without Anima-only tags", () => {
  const p1 = novelAiArtistPreviewPrompt("@shirow_masamune", 1);
  assert.ok(p1.startsWith("shirow masamune, "));
  assert.ok(p1.includes("hatsune miku"));
  assert.ok(p1.includes("rating:general"));
  for (const animaOnly of ["score_9", "score_8", "year 2025", "newest"]) {
    assert.ok(!p1.includes(animaOnly), `unexpected Anima tag: ${animaOnly}`);
  }

  const p2 = novelAiArtistPreviewPrompt("@miwa_shirow", 2);
  assert.ok(p2.startsWith("miwa shirow, "));
  assert.ok(p2.includes("mouse girl"));
  assert.ok(p2.includes("rating:general"));
});

test("NOVELAI_ARTIST_PREVIEW_RECIPE fits Opus free window and 32-bit folded seed", () => {
  const nr = NOVELAI_ARTIST_PREVIEW_RECIPE;
  assert.equal(nr.width % NOVELAI_DIMENSION_STEP, 0);
  assert.equal(nr.height % NOVELAI_DIMENSION_STEP, 0);
  assert.ok(nr.width * nr.height <= OPUS_FREE_PIXELS);
  assert.ok(nr.steps <= OPUS_FREE_STEPS);
  const seed = BigInt(nr.seed);
  assert.ok(seed >= 0n && seed <= 0xffff_ffffn);
  assert.equal(seed, BigInt(ARTIST_PREVIEW_RECIPE.seed) % 0x1_0000_0000n);
});

test("resolveArtistPreviewBackend follows active backend and falls back cleanly", () => {
  // 1. Active NovelAI + key always uses selected NovelAI model even if Anima is installed.
  const activeNai = resolveArtistPreviewBackend({
    selectedNovelAiModel: V45_FULL,
    hasNovelAiKey: true,
    missingAnimaModels: [],
    novelAiEffort: NAI_EFFORT_HIGH,
    isOpus: true,
    opusAllowanceEmpty: true,
  });
  assert.equal(activeNai.kind, "novelai");
  if (activeNai.kind === "novelai") {
    assert.equal(activeNai.model.id, V45_FULL.id);
    assert.equal(activeNai.fallback, false);
    assert.equal(activeNai.freeOnOpus, true);
    assert.equal(activeNai.estimatedAnlas, 0);
  }

  // 2. Local model + Anima installed uses Anima even if a NovelAI key is saved.
  assert.deepEqual(
    resolveArtistPreviewBackend({
      selectedNovelAiModel: null,
      hasNovelAiKey: true,
      missingAnimaModels: [],
      novelAiEffort: NAI_EFFORT_HIGH,
      isOpus: false,
      opusAllowanceEmpty: false,
    }),
    { kind: "anima" },
  );

  // 3. Local model + Anima missing + key falls back to V5 Full.
  const fallbackNai = resolveArtistPreviewBackend({
    selectedNovelAiModel: null,
    hasNovelAiKey: true,
    missingAnimaModels: MISSING_ANIMA,
    novelAiEffort: NAI_EFFORT_HIGH,
    isOpus: true,
    opusAllowanceEmpty: false,
  });
  assert.equal(fallbackNai.kind, "novelai");
  if (fallbackNai.kind === "novelai") {
    assert.equal(fallbackNai.model.id, V5_FULL.id);
    assert.equal(fallbackNai.fallback, true);
    assert.equal(fallbackNai.freeOnOpus, true);
    assert.equal(fallbackNai.estimatedAnlas, 0);
  }

  // 4. Local model + Anima missing + no key is unavailable with needsNovelAiKey = false.
  assert.deepEqual(
    resolveArtistPreviewBackend({
      selectedNovelAiModel: null,
      hasNovelAiKey: false,
      missingAnimaModels: MISSING_ANIMA,
      novelAiEffort: NAI_EFFORT_HIGH,
      isOpus: false,
      opusAllowanceEmpty: false,
    }),
    { kind: "unavailable", missing: MISSING_ANIMA, needsNovelAiKey: false },
  );

  // 5. Selected NovelAI model + no key + Anima missing flags needsNovelAiKey = true.
  assert.deepEqual(
    resolveArtistPreviewBackend({
      selectedNovelAiModel: V5_FULL,
      hasNovelAiKey: false,
      missingAnimaModels: MISSING_ANIMA,
      novelAiEffort: NAI_EFFORT_HIGH,
      isOpus: false,
      opusAllowanceEmpty: false,
    }),
    { kind: "unavailable", missing: MISSING_ANIMA, needsNovelAiKey: true },
  );

  // 6. Selected NovelAI model + no key + Anima installed uses Anima.
  assert.deepEqual(
    resolveArtistPreviewBackend({
      selectedNovelAiModel: V5_FULL,
      hasNovelAiKey: false,
      missingAnimaModels: [],
      novelAiEffort: NAI_EFFORT_HIGH,
      isOpus: false,
      opusAllowanceEmpty: false,
    }),
    { kind: "anima" },
  );
});

test("resolveArtistPreviewBackend computes V5 medium effort and Opus battery costs accurately", () => {
  const highPaid = resolveArtistPreviewBackend({
    selectedNovelAiModel: V5_FULL,
    hasNovelAiKey: true,
    missingAnimaModels: MISSING_ANIMA,
    novelAiEffort: NAI_EFFORT_HIGH,
    isOpus: true,
    opusAllowanceEmpty: true,
  });
  const medPaid = resolveArtistPreviewBackend({
    selectedNovelAiModel: V5_FULL,
    hasNovelAiKey: true,
    missingAnimaModels: MISSING_ANIMA,
    novelAiEffort: NAI_EFFORT_MEDIUM,
    isOpus: false,
    opusAllowanceEmpty: false,
  });
  const v45MedIgnored = resolveArtistPreviewBackend({
    selectedNovelAiModel: V45_FULL,
    hasNovelAiKey: true,
    missingAnimaModels: MISSING_ANIMA,
    novelAiEffort: NAI_EFFORT_MEDIUM,
    isOpus: false,
    opusAllowanceEmpty: false,
  });

  assert.equal(highPaid.kind, "novelai");
  assert.equal(medPaid.kind, "novelai");
  assert.equal(v45MedIgnored.kind, "novelai");
  if (highPaid.kind === "novelai" && medPaid.kind === "novelai" && v45MedIgnored.kind === "novelai") {
    assert.equal(highPaid.effort, NAI_EFFORT_HIGH);
    assert.equal(highPaid.steps, NOVELAI_ARTIST_PREVIEW_RECIPE.steps);
    assert.equal(highPaid.freeOnOpus, false);
    assert.ok(highPaid.estimatedAnlas > 0);

    assert.equal(medPaid.effort, NAI_EFFORT_MEDIUM);
    assert.equal(medPaid.steps, NOVELAI_MEDIUM_EFFORT.steps);
    assert.equal(medPaid.freeOnOpus, false);
    assert.ok(medPaid.estimatedAnlas > 0 && medPaid.estimatedAnlas < highPaid.estimatedAnlas);

    assert.equal(v45MedIgnored.effort, NAI_EFFORT_HIGH);
    assert.equal(v45MedIgnored.steps, NOVELAI_ARTIST_PREVIEW_RECIPE.steps);
  }
});

test("artistPreviewTooltip formats missing, NovelAI free/cost, and Anima tooltips", () => {
  const t = (key: string, params?: Record<string, string | number>) =>
    `${key}:${JSON.stringify(params ?? {})}`;

  assert.equal(
    artistPreviewTooltip({ state: "unavailable", missing: ["a.safetensors"], needsNovelAiKey: false }, t),
    'artist_gallery.generate_preview_missing:{"models":"a.safetensors"}',
  );
  assert.equal(
    artistPreviewTooltip({ state: "unavailable", missing: ["a.safetensors"], needsNovelAiKey: true }, t),
    'artist_gallery.generate_preview_missing_key:{"models":"a.safetensors"}',
  );
  assert.equal(
    artistPreviewTooltip(
      { state: "idle", backend: "novelai", modelLabel: "NovelAI V5 Full", estimatedAnlas: 0, freeOnOpus: true },
      t,
    ),
    'artist_gallery.generate_preview_title_novelai_free:{"model":"NovelAI V5 Full"}',
  );
  assert.equal(
    artistPreviewTooltip(
      { state: "idle", backend: "novelai", modelLabel: "NovelAI V5 Full", estimatedAnlas: 20, freeOnOpus: false },
      t,
    ),
    'artist_gallery.generate_preview_title_novelai_cost:{"model":"NovelAI V5 Full","anlas":"20"}',
  );
  assert.equal(
    artistPreviewTooltip({ state: "idle", backend: "anima" }, t),
    "artist_gallery.generate_preview_title:{}",
  );
});
