import assert from "node:assert/strict";
import test from "node:test";
import { inflateRawSync } from "node:zlib";
import { classifyMediaUrl } from "../src/parsers/media.ts";
import { crc32, createZipBuffer } from "../scripts/zip.mjs";

test("classifyMediaUrl classifies streaming links, audio files, and video files", () => {
  const suno = classifyMediaUrl("https://suno.com/song/12345");
  assert.deepEqual(suno, {
    mediaKind: "audio",
    defaultTarget: "music_link",
    isStreamingLink: true,
  });

  const mp3 = classifyMediaUrl("https://cdn.example.com/music/theme.mp3?download=1");
  assert.deepEqual(mp3, {
    mediaKind: "audio",
    defaultTarget: "music_style",
    isStreamingLink: false,
    filename: "theme.mp3",
  });

  const mp4 = classifyMediaUrl("https://cdn.example.com/clips/scene.mp4#t=2");
  assert.deepEqual(mp4, {
    mediaKind: "video",
    defaultTarget: "video_scene",
    isStreamingLink: false,
    filename: "scene.mp4",
  });

  assert.equal(classifyMediaUrl("https://example.com/docs/page.html"), null);
});

test("createZipBuffer produces valid PKZIP entries with normalized forward slashes", () => {
  const textPayload = "MooshieUI browser extension zip payload ".repeat(10);
  const payload = new TextEncoder().encode(textPayload);
  const zip = createZipBuffer([
    { name: "nested\\hello.txt", data: payload },
    { name: "bin.dat", data: Uint8Array.from([1, 2, 3, 4]) },
  ]);

  const view = new DataView(zip.buffer, zip.byteOffset, zip.byteLength);
  assert.equal(view.getUint32(0, true), 0x04034b50);
  const nameLen = view.getUint16(26, true);
  const compressedSize = view.getUint32(18, true);
  const storedName = new TextDecoder().decode(zip.subarray(30, 30 + nameLen));
  assert.equal(storedName, "nested/hello.txt");

  const method = view.getUint16(8, true);
  const entryPayload = zip.subarray(30 + nameLen, 30 + nameLen + compressedSize);
  const restored = method === 8 ? inflateRawSync(entryPayload) : entryPayload;
  assert.equal(new TextDecoder().decode(restored), textPayload);
  assert.equal(view.getUint32(14, true), crc32(payload));
  assert.equal(view.getUint32(zip.length - 22, true), 0x06054b50);
});
