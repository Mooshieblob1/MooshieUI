import assert from "node:assert/strict";
import test from "node:test";
import { verifyBytes } from "../src/verify/index.ts";
import { summarizeReport } from "../src/verify/summarize.ts";

function u32BE(n: number): Uint8Array {
  return new Uint8Array([(n >>> 24) & 0xff, (n >>> 16) & 0xff, (n >>> 8) & 0xff, n & 0xff]);
}

function pngChunk(kind: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + data.length);
  out.set(u32BE(data.length), 0);
  for (let i = 0; i < 4; i++) out[4 + i] = kind.charCodeAt(i);
  out.set(data, 8);
  return out;
}

function buildTestPng(chunks: Array<{ kind: string; data: Uint8Array }>): Uint8Array {
  const sig = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = new Uint8Array(13);
  ihdr.set(u32BE(512), 0);
  ihdr.set(u32BE(768), 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  const parts: Uint8Array[] = [sig, pngChunk("IHDR", ihdr)];
  for (const c of chunks) parts.push(pngChunk(c.kind, c.data));
  parts.push(pngChunk("IEND", new Uint8Array(0)));
  const total = parts.reduce((acc, p) => acc + p.length, 0);
  const out = new Uint8Array(total);
  let off = 0;
  for (const p of parts) {
    out.set(p, off);
    off += p.length;
  }
  return out;
}

function textChunkData(keyword: string, text: string): Uint8Array {
  const raw = `${keyword}\0${text}`;
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) out[i] = raw.charCodeAt(i) & 0xff;
  return out;
}

test("verifyBytes detects MooshieUI PNG metadata and summarizes recipe", async () => {
  const swarmJson = JSON.stringify({
    sui_image_params: {
      prompt: "1girl, silver hair, cathedral",
      negativeprompt: "lowres",
      model: "anima_v2",
      seed: 123456,
      steps: 24,
      cfgscale: 4.5,
      sampler: "euler_ancestral",
      scheduler: "beta",
      width: 512,
      height: 768,
    },
  });
  const mooshieMarker = JSON.stringify({
    software: "MooshieUI",
    version: "2.4.27",
    source: "comfyui",
  });
  const bytes = buildTestPng([
    { kind: "tEXt", data: textChunkData("parameters", swarmJson) },
    { kind: "tEXt", data: textChunkData("MooshieUI", mooshieMarker) },
  ]);

  const report = await verifyBytes(bytes);
  const summary = summarizeReport("https://example.com/test.png", report);

  assert.equal(report.format, "png");
  assert.deepEqual(report.container.dimensions, { width: 512, height: 768 });
  assert.equal(summary.isMooshieUi, true);
  assert.equal(summary.isAi, true);
  assert.equal(summary.badgeLabel, "MooshieUI");
  assert.equal(summary.mooshieVersion, "2.4.27");
  assert.equal(summary.recipe?.positivePrompt, "1girl, silver hair, cathedral");
  assert.equal(summary.recipe?.model, "anima_v2");
});

test("verifyBytes identifies non-MooshieUI A1111 recipe and IPTC AI disclosure", async () => {
  const a1111 =
    "1boy, jacket\nNegative prompt: blurry\nSteps: 20, Sampler: DPM++ 2M, CFG scale: 7, Seed: 42, Size: 512x768, Model: sdxlBase";
  const xmp =
    '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:iptcExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/" iptcExt:DigitalSourceType="http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia"/></rdf:RDF></x:xmpmeta>';

  const bytes = buildTestPng([
    { kind: "tEXt", data: textChunkData("parameters", a1111) },
    { kind: "tEXt", data: textChunkData("XML:com.adobe.xmp", xmp) },
  ]);

  const report = await verifyBytes(bytes);
  const summary = summarizeReport("https://example.com/a1111.png", report);

  assert.equal(summary.isMooshieUi, false);
  assert.equal(summary.isAi, true);
  assert.equal(summary.badgeLabel, "A1111");
  assert.equal(summary.iptcDisclosed, true);
  assert.equal(summary.recipe?.positivePrompt, "1boy, jacket");
  assert.equal(summary.recipe?.seed, "42");
});
