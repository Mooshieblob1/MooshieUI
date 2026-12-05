import assert from "node:assert/strict";
import test from "node:test";
import {
  cleanNovelAiNegativePrompt,
  cleanNovelAiPositivePrompt,
} from "../../src/lib/utils/novelaiImportClean.ts";

const V5_HEAVY =
  "lowres, artistic error, film grain, scan artifacts, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, dithering, halftone, screentone, multiple views, logo, too many watermarks, negative space, blank page";

test("V5 Standard strips trailing quality stack while preserving user-written masterpiece and removing no text", () => {
  const res = cleanNovelAiPositivePrompt(
    "copyright:Dragon Ball Super, 1girl, cowboy shot, finished art, clean lineart, color, detailed background, masterpiece, very aesthetic, masterpiece, no text",
    {
      model: "nai-diffusion-5-full",
      mooshie_novelai_quality_toggle: "true",
      mooshie_novelai_quality_preset: "0",
    },
  );
  assert.equal(
    res.prompt,
    "copyright:Dragon Ball Super, 1girl, cowboy shot, finished art, clean lineart, color, detailed background, masterpiece",
  );
  assert.deepEqual(res.matchedQuality, { toggle: true, preset: 0 });
});

test("V5 with Quality Tags explicitly off (tag_hint_qt=0) preserves user quality words untouched", () => {
  const prompt =
    "copyright:Dragon Ball Super, 1girl, cowboy shot, finished art, clean lineart, color, detailed background, masterpiece";
  const res = cleanNovelAiPositivePrompt(prompt, {
    model: "nai-diffusion-5-full",
    mooshie_novelai_quality_toggle: "false",
  });
  assert.equal(res.prompt, prompt);
  assert.equal(res.matchedQuality, null);

  // Even if someone manually typed the exact V5 stack while tag_hint_qt was 0, do not strip it.
  const explicitMatch = `${prompt}, very aesthetic, masterpiece, no text`;
  const res2 = cleanNovelAiPositivePrompt(explicitMatch, {
    model: "nai-diffusion-5-full",
    mooshie_novelai_quality_toggle: "false",
  });
  assert.equal(res2.prompt, explicitMatch);
  assert.equal(res2.matchedQuality, null);
});

test("V5 Light, V4.5 Full, V4.5 Curated (current and legacy), and V4 Full stacks strip cleanly", () => {
  assert.deepEqual(
    cleanNovelAiPositivePrompt("1girl, rain, very aesthetic, amazing quality, no text", {
      model: "nai-diffusion-5-full",
      mooshie_novelai_quality_toggle: "true",
      mooshie_novelai_quality_preset: "1",
    }),
    { prompt: "1girl, rain", matchedQuality: { toggle: true, preset: 1 } },
  );

  // V4.5 Full current (novelai.net) & legacy (location, ...)
  assert.deepEqual(
    cleanNovelAiPositivePrompt("1girl, very aesthetic, masterpiece, no text", {
      model: "nai-diffusion-4-5-full",
    }),
    { prompt: "1girl", matchedQuality: { toggle: true, preset: 0 } },
  );
  assert.deepEqual(
    cleanNovelAiPositivePrompt("1girl, location, very aesthetic, masterpiece, no text", {
      model: "nai-diffusion-4-5-full",
    }),
    { prompt: "1girl", matchedQuality: { toggle: true, preset: 0 } },
  );

  // V4.5 Curated current (novelai.net) & legacy MooshieUI
  assert.deepEqual(
    cleanNovelAiPositivePrompt(
      "1girl, very aesthetic, masterpiece, no text, -0.8::feet::, rating:general",
      { model: "nai-diffusion-4-5-curated" },
    ),
    { prompt: "1girl", matchedQuality: { toggle: true, preset: 0 } },
  );
  assert.deepEqual(
    cleanNovelAiPositivePrompt(
      "1girl, location, masterpiece, no text, -0.8::feet::, rating:general",
      { model: "nai-diffusion-4-5-curated" },
    ),
    { prompt: "1girl", matchedQuality: { toggle: true, preset: 0 } },
  );

  // V4 Full
  assert.deepEqual(
    cleanNovelAiPositivePrompt(
      "1girl, no text, best quality, very aesthetic, absurdres",
      { model: "nai-diffusion-4-full" },
    ),
    { prompt: "1girl", matchedQuality: { toggle: true, preset: 0 } },
  );
});

test("V5 multiline hybrid prompts and Text: blocks survive verbatim", () => {
  const hybrid =
    "1girl, solo, high complexity\n\nShe stands under a neon sign., very aesthetic, masterpiece\nText:\nOPEN\n\n24 HOURS";
  const res = cleanNovelAiPositivePrompt(hybrid, {
    model: "nai-diffusion-5-full",
    mooshie_novelai_quality_toggle: "true",
    mooshie_novelai_quality_preset: "0",
  });
  assert.equal(
    res.prompt,
    "1girl, solo, high complexity\n\nShe stands under a neon sign.\nText:\nOPEN\n\n24 HOURS",
  );
  assert.deepEqual(res.matchedQuality, { toggle: true, preset: 0 });

  // Also handles novelai.net inline `, teXt:` with `no text` still present
  const inlineText = "1girl, sign, very aesthetic, masterpiece, no text, teXt: Hello";
  const resInline = cleanNovelAiPositivePrompt(inlineText, {
    model: "nai-diffusion-5-full",
  });
  assert.equal(resInline.prompt, "1girl, sign, teXt: Hello");
  assert.deepEqual(resInline.matchedQuality, { toggle: true, preset: 0 });
});

test("cleanNovelAiNegativePrompt strips nsfw guard + UC preset prefix and keeps custom UC tags", () => {
  const withCustom = cleanNovelAiNegativePrompt(
    `nsfw, ${V5_HEAVY}, rough sketch, bad art`,
    {
      model: "nai-diffusion-5-full",
      mooshie_novelai_uc_preset: "0",
    },
  );
  assert.deepEqual(withCustom, {
    negative: "rough sketch, bad art",
    matchedUcPreset: 0,
  });

  const onlyPreset = cleanNovelAiNegativePrompt(`nsfw, ${V5_HEAVY}`, {
    model: "nai-diffusion-5-full",
    mooshie_novelai_uc_preset: "0",
  });
  assert.deepEqual(onlyPreset, {
    negative: "",
    matchedUcPreset: 0,
  });

  // Preset None (stored index 3) must not strip anything.
  const nonePreset = cleanNovelAiNegativePrompt("nsfw, lowres, rough sketch", {
    model: "nai-diffusion-5-full",
    mooshie_novelai_uc_preset: "3",
  });
  assert.deepEqual(nonePreset, {
    negative: "nsfw, lowres, rough sketch",
    matchedUcPreset: null,
  });

  // Leading `nsfw` without a matching preset stays intact.
  const unmatchedNsfw = cleanNovelAiNegativePrompt("nsfw, custom negative", {
    model: "nai-diffusion-5-full",
  });
  assert.deepEqual(unmatchedNsfw, {
    negative: "nsfw, custom negative",
    matchedUcPreset: null,
  });
});
