/**
 * Chromium MV3 Offscreen Document host for local TrustMark WASM decoding.
 * Listens exclusively for `OFFSCREEN_SCAN_TRUSTMARK` messages and returns
 * the decoded TrustMark status without routing outside the extension.
 */

import { base64ToBytes } from "../shared/bytes.ts";
import { ext } from "../shared/webext.ts";
import { scanTrustMark } from "../verify/trustmark.ts";

interface OffscreenScanRequest {
  type: "OFFSCREEN_SCAN_TRUSTMARK";
  imageBase64: string;
  mimeType?: string;
}

ext.runtime.onMessage((raw) => {
  if (!raw || typeof raw !== "object" || !("type" in raw)) {
    return undefined;
  }
  const msg = raw as { type?: string };
  if (msg.type !== "OFFSCREEN_SCAN_TRUSTMARK") {
    return undefined;
  }
  const req = raw as OffscreenScanRequest;
  return (async () => {
    try {
      const bytes = base64ToBytes(req.imageBase64);
      const copy = new Uint8Array(bytes.byteLength);
      copy.set(bytes);
      const blob = new Blob([copy.buffer], { type: req.mimeType || "image/png" });
      const result = await scanTrustMark(blob);
      return { ok: true, result };
    } catch (err) {
      return {
        ok: false,
        error: err instanceof Error ? err.message : String(err),
      };
    }
  })();
});
