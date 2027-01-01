import { readTempImage } from "./api.js";
import { authHeaders, isTauri } from "./ipc.js";

export * from "./controlnetPreviewLogic.js";

export async function imageBytesFromPreprocessorEvent(
  data: any,
): Promise<{ bytes: number[]; blob: Blob } | null> {
  if (data?.temp_filename) {
    try {
      if (isTauri) {
        const rawBytes = await readTempImage(data.temp_filename);
        return {
          bytes: rawBytes,
          blob: new Blob([new Uint8Array(rawBytes)], { type: "image/png" }),
        };
      }
      const resp = await fetch(
        `/internal-api/_temp_image/${encodeURIComponent(data.temp_filename)}`,
        { headers: authHeaders() },
      );
      if (!resp.ok) return null;
      const ab = await resp.arrayBuffer();
      return {
        bytes: Array.from(new Uint8Array(ab)),
        blob: new Blob([ab], { type: resp.headers.get("content-type") ?? "image/png" }),
      };
    } catch {
      return null;
    }
  } else if (data?.image) {
    const binary = atob(data.image);
    const bytes = Array.from(binary, (c) => c.charCodeAt(0));
    return { bytes, blob: new Blob([new Uint8Array(bytes)], { type: "image/png" }) };
  }
  return null;
}
