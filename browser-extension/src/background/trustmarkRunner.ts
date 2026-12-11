import { scanTrustMark, type TrustMarkScanResult } from "../verify/trustmark.ts";

/**
 * Firefox MV3 event page runner: executes TrustMark ONNX WASM decoding directly.
 */
export function runTrustMarkDecoder(
  bytes: Uint8Array,
  mimeType: string,
): Promise<TrustMarkScanResult> {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  return scanTrustMark(new Blob([copy.buffer], { type: mimeType || "image/png" }));
}
