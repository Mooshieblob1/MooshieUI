import assert from "node:assert/strict";
import test from "node:test";
import { artistTagPromptBody, isArtistTagToken } from "../../src/lib/utils/artistTag.ts";
import {
  DEEP_LINK_MAX_SOURCE_CHARS,
  DEEP_LINK_MAX_TAGS_CHARS,
  DEEP_LINK_MAX_TAG_TOKENS,
  formatDeepLinkArtistToken,
  parseArtistDeepLink,
  parseWeightedArtistToken,
} from "../../src/lib/utils/deepLink.ts";

const comfyFormat = (tag: string) => `@${artistTagPromptBody(tag)}`;
const naiFormat = (tag: string) => artistTagPromptBody(tag, { escapeParens: false });

test("parses single unweighted artist deep link and optional source", () => {
  const parsed = parseArtistDeepLink("mooshieui://artist?tags=%40dairi&source=anima-gallery");
  assert.deepEqual(parsed, {
    tokens: [{ tag: "@dairi", weight: null }],
    source: "anima-gallery",
  });
});

test("parses weighted artist mix with trailing slash and uppercase scheme/host", () => {
  const mix = parseArtistDeepLink(
    "MOOSHIEUI://ARTIST/?tags=%40dairi%2C%28%40ebifurya%3A1.3%29&source=anima-gallery",
  );
  assert.deepEqual(mix, {
    tokens: [
      { tag: "@dairi", weight: null },
      { tag: "@ebifurya", weight: "1.3" },
    ],
    source: "anima-gallery",
  });
});

test("formats ComfyUI paren-escaped and NovelAI weighted tokens with digit guard", () => {
  const parsed = parseArtistDeepLink(
    "mooshieui://artist?tags=%40mitsu_%28mitsu_art%29%2C%28%40mitsu_%28mitsu_art%29%3A1.2%29%2C%28as109%3A1.2%29",
  );
  assert.ok(parsed);
  assert.equal(parsed.tokens.length, 3);

  const comfy = parsed.tokens.map((t) => formatDeepLinkArtistToken(t, comfyFormat, false));
  assert.deepEqual(comfy, [
    "@mitsu \\(mitsu art\\)",
    "(@mitsu \\(mitsu art\\):1.2)",
    "(@as109:1.2)",
  ]);

  const nai = parsed.tokens.map((t) => formatDeepLinkArtistToken(t, naiFormat, true));
  assert.deepEqual(nai, [
    "mitsu (mitsu art)",
    "1.2::mitsu (mitsu art)::",
    "1.2::as109,::",
  ]);
  assert.equal(artistTagPromptBody("tetsurou_(fe+)", { escapeParens: false }), "tetsurou (fe\\+)");
  assert.equal(
    artistTagPromptBody("mitsu_\\(mitsu_art\\)", { escapeParens: false }),
    "mitsu (mitsu art)",
  );
});

test("collapses neutral 1.0 weight and rejects invalid/out-of-range weights", () => {
  assert.deepEqual(parseWeightedArtistToken("(@dairi:1.0)"), { tag: "@dairi", weight: null });
  assert.deepEqual(parseWeightedArtistToken("1.00::dairi::"), { tag: "dairi", weight: null });
  assert.deepEqual(parseWeightedArtistToken("1.2::as109,::"), { tag: "as109", weight: "1.2" });
  assert.equal(parseWeightedArtistToken("(@dairi:0)"), null);
  assert.equal(parseWeightedArtistToken("(@dairi:10.5)"), null);
});

test("rejects directives and unbalanced parentheses", () => {
  assert.equal(parseWeightedArtistToken("@preset:foo"), null);
  assert.equal(parseWeightedArtistToken("@[chunk]"), null);
  assert.equal(parseWeightedArtistToken("<lora:my_lora:1>"), null);
  assert.equal(parseWeightedArtistToken("(@preset:foo:1.2)"), null);
  assert.equal(parseWeightedArtistToken("(@[chunk]:1.2)"), null);
  assert.equal(parseWeightedArtistToken("(@a:1.2) (@b:1.3)"), null);

  assert.equal(
    parseArtistDeepLink("mooshieui://artist?tags=%40preset%3Afoo%2C%3Clora%3Ax%3A1%3E"),
    null,
  );
});

test("strips control characters and enforces tag length, token count, and source bounds", () => {
  const dirty = parseArtistDeepLink(
    "mooshieui://artist?tags=%40dai%0Ari%0D%09&source=anima%0A-gallery-" + "x".repeat(100),
  );
  assert.ok(dirty);
  assert.deepEqual(dirty.tokens, [{ tag: "@dairi", weight: null }]);
  assert.equal(dirty.source?.length, DEEP_LINK_MAX_SOURCE_CHARS);
  assert.ok(!dirty.source?.includes("\n"));

  const manyTags = Array.from({ length: 30 }, (_, i) => `@artist_${i}`).join(",");
  const cappedCount = parseArtistDeepLink(
    `mooshieui://artist?tags=${encodeURIComponent(manyTags)}`,
  );
  assert.ok(cappedCount);
  assert.equal(cappedCount.tokens.length, DEEP_LINK_MAX_TAG_TOKENS);

  // Build tags string exceeding 1,024 chars so the partial trailing token is dropped cleanly.
  const longParts = Array.from({ length: 100 }, (_, i) => `@artist_name_${String(i).padStart(3, "0")}`);
  const longTags = longParts.join(",");
  assert.ok(longTags.length > DEEP_LINK_MAX_TAGS_CHARS);
  const cappedLen = parseArtistDeepLink(
    `mooshieui://artist?tags=${encodeURIComponent(longTags)}`,
  );
  assert.ok(cappedLen);
  assert.ok(cappedLen.tokens.length > 0);
  const lastTag = cappedLen.tokens[cappedLen.tokens.length - 1].tag;
  assert.match(lastTag, /^@artist_name_\d{3}$/);
});

test("rejects disallowed schemes, hosts, paths, userinfo, and ports", () => {
  for (const bad of [
    "",
    "https://artist?tags=%40dairi",
    "javascript:alert(1)",
    "mooshieui://settings?tags=%40dairi",
    "mooshieui://generate?tags=%40dairi",
    "mooshieui://artist/evil?tags=%40dairi",
    "mooshieui://user:pass@artist?tags=%40dairi",
    "mooshieui://artist:8080?tags=%40dairi",
    "mooshieui://artist",
    "mooshieui://artist?tags=%0A%0D",
  ]) {
    assert.equal(parseArtistDeepLink(bad), null, `expected null for ${bad}`);
  }
});

test("isArtistTagToken recognizes weighted ComfyUI and NovelAI artist tokens", () => {
  assert.equal(isArtistTagToken("(@dairi:1.3)", "@"), true);
  assert.equal(isArtistTagToken("(@mitsu_\\(mitsu_art\\):1.2)", "@"), true);
  assert.equal(isArtistTagToken("(@preset:foo:1.2)", "@"), false);
  assert.equal(isArtistTagToken("(@[chunk]:1.2)", "@"), false);
  assert.equal(isArtistTagToken("1.3::@dairi::", "@"), true);

  const index = new Map([
    ["ebifurya", { tag: "@ebifurya", slug: "ebifurya", count: 100, url: "" }],
    ["as109", { tag: "@as109", slug: "as109", count: 100, url: "" }],
  ]) as any;
  assert.equal(isArtistTagToken("1.3::ebifurya::", "", index), true);
  assert.equal(isArtistTagToken("1.2::as109,::", "", index), true);
  assert.equal(isArtistTagToken("1.3::1girl::", "", index), false);
});
