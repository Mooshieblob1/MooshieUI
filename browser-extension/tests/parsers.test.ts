import assert from "node:assert/strict";
import test from "node:test";
import { cleanBooruTag, detectBooruSite, selectBooruTags } from "../src/parsers/booru.ts";
import { inferModelCategory, parseCivitaiPageUrl, parseHuggingFaceUrl } from "../src/parsers/civitai.ts";
import { base64ToBytes, bytesToBase64, isLoopbackBridgeUrl } from "../src/shared/bytes.ts";
import { parsePairingInput } from "../src/shared/storage.ts";

test("parseCivitaiPageUrl supports civitai.com and civitai.red with optional version ID", () => {
  assert.deepEqual(
    parseCivitaiPageUrl("https://civitai.com/models/12345/my-model?modelVersionId=67890"),
    { modelId: 12345, versionId: 67890 },
  );
  assert.deepEqual(parseCivitaiPageUrl("https://civitai.red/models/999"), {
    modelId: 999,
    versionId: null,
  });
  assert.equal(parseCivitaiPageUrl("https://example.com/models/123"), null);
});

test("parseHuggingFaceUrl extracts repo, path, filename, and category", () => {
  const lora = parseHuggingFaceUrl(
    "https://huggingface.co/alice/my-style-lora/blob/main/weights/anime_style.safetensors",
  );
  assert.deepEqual(lora, {
    hfRepo: "alice/my-style-lora",
    hfPath: "weights/anime_style.safetensors",
    filename: "anime_style.safetensors",
    category: "loras",
    revision: "main",
    resolveUrl: "https://huggingface.co/alice/my-style-lora/resolve/main/weights/anime_style.safetensors",
  });

  assert.equal(inferModelCategory("foo/vae/ae.safetensors"), "vae");
  assert.equal(inferModelCategory("alice/floral-xl/weights/model.safetensors"), "checkpoints");
  assert.equal(
    parseHuggingFaceUrl("https://huggingface.co/alice/repo/blob/main/README.md"),
    null,
  );
});

test("booru helpers detect supported sites, clean underscores, and deduplicate", () => {
  assert.equal(detectBooruSite("https://danbooru.donmai.us/posts/12345"), "danbooru");
  assert.equal(
    detectBooruSite("https://gelbooru.com/index.php?page=post&s=view&id=99"),
    "gelbooru",
  );
  assert.equal(
    detectBooruSite("https://safebooru.org/index.php?page=post&s=view&id=99"),
    "safebooru",
  );
  assert.equal(detectBooruSite("https://animadex.moe/posts/42"), "animadex");
  assert.equal(detectBooruSite("https://danbooru.donmai.us/posts"), null);

  assert.equal(cleanBooruTag("blue_eyes"), "blue eyes");
  assert.deepEqual(
    selectBooruTags(
      {
        artist: ["artist_name"],
        character: ["hatsune_miku"],
        copyright: ["vocaloid"],
        general: ["Blue_Eyes", "hatsune miku", "twintails"],
        meta: ["highres"],
      },
      {
        includeArtist: true,
        includeCharacter: true,
        includeCopyright: true,
        includeGeneral: true,
        includeMeta: false,
      },
    ),
    ["artist name", "hatsune miku", "vocaloid", "Blue Eyes", "twintails"],
  );
});

test("pairing parser and base64 roundtrip validate loopback bridge config", () => {
  const parsed = parsePairingInput(
    '{"url": "http://127.0.0.1:3220/", "token": "secret-token-value"}',
  );
  assert.deepEqual(parsed, { url: "http://127.0.0.1:3220", token: "secret-token-value" });

  // Non-loopback URLs are dropped even if JSON is passed.
  const remoteAttempt = parsePairingInput(
    '{"url": "https://evil.example:3220", "token": "secret-token-value"}',
  );
  assert.deepEqual(remoteAttempt, { token: "secret-token-value" });
  assert.equal(isLoopbackBridgeUrl("http://127.0.0.1:3220"), true);
  assert.equal(isLoopbackBridgeUrl("http://192.168.1.50:3220"), false);

  const sample = new Uint8Array([0, 127, 255, 42, 13, 10]);
  assert.deepEqual(base64ToBytes(bytesToBase64(sample)), sample);
});
