import assert from "node:assert/strict";
import test from "node:test";
import {
  MOOSHIE_ID_BITS,
  MOOSHIE_TAG_BITS,
  PAYLOAD_BITS,
  decodeTrustMarkBits,
  decodeTrustMarkLogits,
  encodeTrustMarkPayloadBits,
} from "../src/verify/bch.ts";

function makeMooshieDataBits(idValue: bigint): string {
  const idBits = idValue.toString(2).padStart(MOOSHIE_ID_BITS, "0");
  return `${MOOSHIE_TAG_BITS}${idBits}`;
}

test("TrustMark BCH-5 round-trips MooshieUI ID bits and corrects up to 5 bit flips", () => {
  const idValue = 0x123456789abcden & ((1n << BigInt(MOOSHIE_ID_BITS)) - 1n);
  const expectedHex = "0x" + idValue.toString(16).padStart(14, "0");
  const cleanPayload = encodeTrustMarkPayloadBits(makeMooshieDataBits(idValue), "Bch5");
  assert.equal(cleanPayload.length, PAYLOAD_BITS);

  const cleanDecoded = decodeTrustMarkBits(cleanPayload);
  assert.ok(cleanDecoded);
  assert.equal(cleanDecoded.version, "Bch5");
  assert.equal(cleanDecoded.isMooshieUi, true);
  assert.equal(cleanDecoded.mooshieIdHex, expectedHex);

  // Flip 4 bits across data + ECC regions and verify BCH-5 error correction recovers ID.
  const chars = cleanPayload.split("");
  for (const idx of [3, 19, 44, 72]) {
    chars[idx] = chars[idx] === "0" ? "1" : "0";
  }
  const noisyDecoded = decodeTrustMarkBits(chars.join(""));
  assert.ok(noisyDecoded);
  assert.equal(noisyDecoded.isMooshieUi, true);
  assert.equal(noisyDecoded.mooshieIdHex, expectedHex);
});

test("TrustMark logits decoder validates length and decodes signed float predictions", () => {
  const idValue = 0x0abcde0123456n;
  const payload = encodeTrustMarkPayloadBits(makeMooshieDataBits(idValue), "Bch5");
  const logits = new Float32Array(PAYLOAD_BITS);
  for (let i = 0; i < PAYLOAD_BITS; i++) {
    logits[i] = payload[i] === "1" ? 1.85 : -1.92;
  }

  const decoded = decodeTrustMarkLogits(logits);
  assert.ok(decoded);
  assert.equal(decoded.isMooshieUi, true);
  assert.equal(decoded.mooshieIdHex, "0x00abcde0123456");

  assert.equal(decodeTrustMarkLogits(new Float32Array(99)), null);
});

test("TrustMark distinguishes third-party BCH watermarks from MooshieUI payloads", () => {
  const thirdPartyData = "01010101".repeat(8).slice(0, 68);
  const payload = encodeTrustMarkPayloadBits(thirdPartyData, "Bch4");
  const decoded = decodeTrustMarkBits(payload);
  assert.ok(decoded);
  assert.equal(decoded.version, "Bch4");
  assert.equal(decoded.isMooshieUi, false);
  assert.equal(decoded.mooshieIdHex, null);
});
