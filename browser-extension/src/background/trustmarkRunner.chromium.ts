import { bytesToBase64 } from "../shared/bytes.ts";
import { ext } from "../shared/webext.ts";
import type { TrustMarkScanResult } from "../verify/trustmark.ts";

/**
 * Chromium MV3 runner: delegates ONNX WASM decoding to the extension Offscreen
 * Document so the service worker bundle never pulls in `onnxruntime-web`.
 */
export async function runTrustMarkDecoder(
  bytes: Uint8Array,
  mimeType: string,
): Promise<TrustMarkScanResult> {
  await ext.offscreen.ensureDocument(
    "offscreen.html",
    "Decode invisible TrustMark watermarks locally via ONNX Runtime WASM",
  );
  const resp = await ext.runtime.sendMessage<{
    ok?: boolean;
    result?: TrustMarkScanResult;
    error?: string;
  }>({
    type: "OFFSCREEN_SCAN_TRUSTMARK",
    imageBase64: bytesToBase64(bytes),
    mimeType,
  });
  if (!resp?.ok || !resp.result) {
    throw new Error(resp?.error || "TrustMark decoder failed");
  }
  return resp.result;
}
