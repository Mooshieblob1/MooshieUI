import { bytesToBase64, isLoopbackBridgeUrl } from "./bytes.ts";
import type {
  BridgeDownloadStatus,
  BridgeGalleryLookupResponse,
  BridgeGalleryRecentItem,
  BridgeInterrogateResponse,
  BridgeJobStatus,
  BridgeMediaImportResponse,
  BridgeModelCheckResponse,
  BridgeModelDownloadResponse,
  BridgeOutcome,
  BridgeQueueResponse,
  BridgeSetupEntry,
  BridgeStatusResponse,
  ExtensionImageTarget,
  ExtensionMediaTarget,
  ExtensionSettings,
  ExtensionTextTarget,
} from "./types.ts";

async function bridgeJson<T>(
  settings: ExtensionSettings,
  method: "GET" | "POST",
  path: string,
  body?: unknown,
): Promise<BridgeOutcome<T>> {
  if (!settings.bridgeToken.trim()) {
    return { ok: false, code: "not_paired", error: "Pair your extension in Settings first." };
  }
  if (!isLoopbackBridgeUrl(settings.bridgeUrl)) {
    return {
      ok: false,
      code: "invalid_url",
      error: "Bridge URL must target loopback (http://127.0.0.1 or http://localhost).",
    };
  }

  const endpoint = `${settings.bridgeUrl.replace(/\/+$/, "")}${path}`;
  let response: Response;
  try {
    response = await fetch(endpoint, {
      method,
      headers: {
        Authorization: `Bearer ${settings.bridgeToken.trim()}`,
        ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
  } catch (err) {
    return {
      ok: false,
      code: "offline",
      error: err instanceof Error ? err.message : "Could not reach MooshieUI",
    };
  }

  let parsed: Record<string, unknown> | null = null;
  try {
    parsed = (await response.json()) as Record<string, unknown>;
  } catch {
    parsed = null;
  }

  if (response.status === 401 || response.status === 403) {
    return {
      ok: false,
      code: "unauthorized",
      status: response.status,
      error:
        (parsed && typeof parsed.error === "string" && parsed.error) ||
        "Pairing token rejected by MooshieUI.",
    };
  }

  if (!response.ok) {
    return {
      ok: false,
      code: "http_error",
      status: response.status,
      error:
        (parsed && typeof parsed.error === "string" && parsed.error) ||
        `MooshieUI bridge returned HTTP ${response.status}`,
    };
  }

  return { ok: true, data: parsed as unknown as T };
}

export const bridgeClient = {
  getStatus(settings: ExtensionSettings): Promise<BridgeOutcome<BridgeStatusResponse>> {
    return bridgeJson<BridgeStatusResponse>(settings, "GET", "/api/v1/status");
  },

  importImage(
    settings: ExtensionSettings,
    payload: {
      imageBase64: string;
      filename?: string;
      mimeType?: string;
      target: ExtensionImageTarget;
      sourceUrl?: string;
      pageTitle?: string;
      focus?: boolean;
    },
  ): Promise<
    BridgeOutcome<{
      ok: boolean;
      target: string;
      temp_filename: string | null;
      gallery_filename: string | null;
    }>
  > {
    return bridgeJson(settings, "POST", "/api/v1/import/image", {
      image_base64: payload.imageBase64,
      filename: payload.filename,
      mime_type: payload.mimeType,
      target: payload.target,
      source_url: payload.sourceUrl,
      page_title: payload.pageTitle,
      focus: payload.focus,
    });
  },

  importText(
    settings: ExtensionSettings,
    payload: {
      text: string;
      target: ExtensionTextTarget;
      negative?: string;
      name?: string;
      tags?: string[];
      sourceUrl?: string;
      focus?: boolean;
    },
  ): Promise<BridgeOutcome<{ ok: boolean; target: string; name?: string }>> {
    return bridgeJson(settings, "POST", "/api/v1/import/text", {
      text: payload.text,
      target: payload.target,
      negative: payload.negative,
      name: payload.name,
      tags: payload.tags,
      source_url: payload.sourceUrl,
      focus: payload.focus,
    });
  },

  interrogate(
    settings: ExtensionSettings,
    imageBase64: string,
  ): Promise<BridgeOutcome<BridgeInterrogateResponse>> {
    return bridgeJson(settings, "POST", "/api/v1/interrogate", {
      image_base64: imageBase64,
    });
  },

  checkModels(
    settings: ExtensionSettings,
    payload: {
      hashes?: string[];
      filenames?: string[];
      civitaiModelId?: number;
      civitaiVersionId?: number;
    },
  ): Promise<BridgeOutcome<BridgeModelCheckResponse>> {
    return bridgeJson(settings, "POST", "/api/v1/models/check", {
      hashes: payload.hashes ?? [],
      filenames: payload.filenames ?? [],
      civitai_model_id: payload.civitaiModelId,
      civitai_version_id: payload.civitaiVersionId,
    });
  },

  downloadModel(
    settings: ExtensionSettings,
    payload: {
      source: "civitai" | "huggingface" | "direct";
      civitaiModelId?: number;
      civitaiVersionId?: number;
      hfRepo?: string;
      hfPath?: string;
      category?: string;
      filename?: string;
      url?: string;
    },
  ): Promise<BridgeOutcome<BridgeModelDownloadResponse>> {
    return bridgeJson(settings, "POST", "/api/v1/models/download", {
      source: payload.source,
      civitai_model_id: payload.civitaiModelId,
      civitai_version_id: payload.civitaiVersionId,
      hf_repo: payload.hfRepo,
      hf_path: payload.hfPath,
      category: payload.category,
      filename: payload.filename,
      url: payload.url,
    });
  },

  getDownloads(
    settings: ExtensionSettings,
  ): Promise<BridgeOutcome<{ ok: boolean; downloads: BridgeDownloadStatus[] }>> {
    return bridgeJson(settings, "GET", "/api/v1/downloads");
  },

  getQueue(settings: ExtensionSettings): Promise<BridgeOutcome<BridgeQueueResponse>> {
    return bridgeJson(settings, "GET", "/api/v1/queue");
  },

  cancelQueue(
    settings: ExtensionSettings,
    payload: { promptId?: string; all?: boolean },
  ): Promise<BridgeOutcome<{ ok: boolean }>> {
    return bridgeJson(settings, "POST", "/api/v1/queue/cancel", {
      prompt_id: payload.promptId,
      all: payload.all ?? !payload.promptId,
    });
  },

  getRecentGallery(
    settings: ExtensionSettings,
    limit = 12,
  ): Promise<BridgeOutcome<{ ok: boolean; items: BridgeGalleryRecentItem[] }>> {
    return bridgeJson(settings, "GET", `/api/v1/gallery/recent?limit=${limit}`);
  },

  lookupGallery(
    settings: ExtensionSettings,
    query: string | { imageBase64?: string; watermarkIdHex?: string },
  ): Promise<BridgeOutcome<BridgeGalleryLookupResponse>> {
    const body =
      typeof query === "string"
        ? { image_base64: query }
        : {
            image_base64: query.imageBase64,
            watermark_id_hex: query.watermarkIdHex,
          };
    return bridgeJson(settings, "POST", "/api/v1/gallery/lookup", body);
  },

  revealGallery(
    settings: ExtensionSettings,
    filename: string,
  ): Promise<BridgeOutcome<{ ok: boolean; filename: string }>> {
    return bridgeJson(settings, "POST", "/api/v1/gallery/reveal", { filename });
  },

  importMedia(
    settings: ExtensionSettings,
    payload: {
      url?: string;
      mediaBase64?: string;
      filename?: string;
      mediaKind: "audio" | "video";
      target: ExtensionMediaTarget;
      sourceUrl?: string;
      focus?: boolean;
    },
  ): Promise<BridgeOutcome<BridgeMediaImportResponse>> {
    return bridgeJson(settings, "POST", "/api/v1/import/media", {
      url: payload.url,
      media_base64: payload.mediaBase64,
      filename: payload.filename,
      media_kind: payload.mediaKind,
      target: payload.target,
      source_url: payload.sourceUrl,
      focus: payload.focus,
    });
  },

  listSetups(
    settings: ExtensionSettings,
  ): Promise<BridgeOutcome<{ ok: boolean; setups: BridgeSetupEntry[] }>> {
    return bridgeJson(settings, "GET", "/api/v1/setups");
  },

  generate(
    settings: ExtensionSettings,
    payload: {
      prompt: string;
      negativePrompt?: string;
      model?: string;
      width?: number;
      height?: number;
      steps?: number;
      cfg?: number;
      seed?: number;
    },
  ): Promise<BridgeOutcome<{ ok: boolean; job: BridgeJobStatus }>> {
    return bridgeJson(settings, "POST", "/api/v1/generate", {
      prompt: payload.prompt,
      negative_prompt: payload.negativePrompt,
      model: payload.model,
      width: payload.width,
      height: payload.height,
      steps: payload.steps,
      cfg: payload.cfg,
      seed: payload.seed,
    });
  },

  getJob(
    settings: ExtensionSettings,
    jobId: string,
  ): Promise<BridgeOutcome<{ ok: boolean; job: BridgeJobStatus }>> {
    return bridgeJson(
      settings,
      "GET",
      `/api/v1/generate/${encodeURIComponent(jobId)}`,
    );
  },

  async fetchBinaryAsDataUrl(
    settings: ExtensionSettings,
    relativePath: string,
  ): Promise<BridgeOutcome<{ dataUrl: string; mimeType: string }>> {
    if (!settings.bridgeToken.trim()) {
      return { ok: false, code: "not_paired", error: "Pair your extension in Settings first." };
    }
    if (!isLoopbackBridgeUrl(settings.bridgeUrl) || !relativePath.startsWith("/api/v1/")) {
      return { ok: false, code: "invalid_url", error: "Invalid bridge asset path." };
    }
    const endpoint = `${settings.bridgeUrl.replace(/\/+$/, "")}${relativePath}`;
    let resp: Response;
    try {
      resp = await fetch(endpoint, {
        method: "GET",
        headers: {
          Authorization: `Bearer ${settings.bridgeToken.trim()}`,
        },
      });
    } catch (err) {
      return {
        ok: false,
        code: "offline",
        error: err instanceof Error ? err.message : "Could not reach MooshieUI",
      };
    }
    if (!resp.ok) {
      return {
        ok: false,
        code: resp.status === 401 ? "unauthorized" : "http_error",
        status: resp.status,
        error: `Asset request failed (${resp.status})`,
      };
    }
    const mimeType = resp.headers.get("content-type")?.split(";")[0]?.trim() || "image/png";
    const bytes = new Uint8Array(await resp.arrayBuffer());
    return {
      ok: true,
      data: {
        dataUrl: `data:${mimeType};base64,${bytesToBase64(bytes)}`,
        mimeType,
      },
    };
  },
};
