/**
 * Pure URL parsers for CivitAI (`civitai.com` / `civitai.red`) and Hugging Face
 * model pages. Safe for unit tests in Node with zero DOM dependencies.
 */

export interface CivitAiPageRef {
  modelId: number;
  versionId: number | null;
}

export interface HuggingFaceFileRef {
  hfRepo: string;
  hfPath: string;
  filename: string;
  category: string;
  revision: string;
  resolveUrl: string;
}

const HF_MODEL_EXT_RE = /\.(safetensors|gguf|ckpt|pt|pth|bin|onnx|sft)$/i;

export function isCivitAiHostname(hostname: string): boolean {
  const host = hostname.toLowerCase();
  return (
    host === "civitai.com" ||
    host === "www.civitai.com" ||
    host === "civitai.red" ||
    host === "www.civitai.red"
  );
}

/**
 * Parse a CivitAI model page URL (`/models/<id>` or `?modelVersionId=<vid>`).
 * Supports both `civitai.com` and `civitai.red`.
 */
export function parseCivitaiPageUrl(rawUrl: string): CivitAiPageRef | null {
  try {
    const parsed = new URL(rawUrl);
    if (!isCivitAiHostname(parsed.hostname)) return null;
    const match = parsed.pathname.match(/\/models\/(\d+)(?:\/|$)/);
    if (!match) return null;
    const modelId = Number(match[1]);
    if (!Number.isSafeInteger(modelId) || modelId <= 0) return null;
    const vidRaw = parsed.searchParams.get("modelVersionId");
    const vid = vidRaw ? Number(vidRaw) : NaN;
    return {
      modelId,
      versionId: Number.isSafeInteger(vid) && vid > 0 ? vid : null,
    };
  } catch {
    return null;
  }
}

/** Infer ComfyUI model folder category from Hugging Face repo/path hints. */
export function inferModelCategory(pathOrFilename: string): string {
  const lower = pathOrFilename.toLowerCase();
  if (lower.includes("controlnet") || lower.includes("control_lora") || lower.includes("union")) {
    return "controlnet";
  }
  if (/(?:^|[/_-])(lora|loras|locon|dora)(?:$|[/_.-])/.test(lower)) {
    return "loras";
  }
  if (lower.includes("/vae") || lower.includes("_vae") || lower.endsWith(".vae.safetensors")) {
    return "vae";
  }
  if (lower.includes("upscale") || lower.includes("esrgan") || lower.includes("realesrgan") || lower.includes("swinir")) {
    return "upscale_models";
  }
  if (lower.includes("latent_upscale")) {
    return "latent_upscale_models";
  }
  if (
    lower.includes("text_encoder") ||
    lower.includes("t5xxl") ||
    lower.includes("umt5") ||
    lower.includes("clip_l") ||
    lower.includes("qwen_") ||
    lower.includes("gemma")
  ) {
    return "text_encoders";
  }
  if (lower.includes("diffusion_models") || lower.includes("split_files/diffusion_models") || lower.includes("unet")) {
    return "diffusion_models";
  }
  if (lower.includes("embedding") || lower.includes("textual_inversion")) {
    return "embeddings";
  }
  return "checkpoints";
}

/**
 * Parse a Hugging Face model file URL (`https://huggingface.co/<owner>/<repo>/blob/<rev>/<path>`
 * or `resolve/<rev>/<path>`).
 */
export function parseHuggingFaceUrl(rawUrl: string): HuggingFaceFileRef | null {
  try {
    const parsed = new URL(rawUrl);
    const host = parsed.hostname.toLowerCase();
    if (host !== "huggingface.co" && host !== "www.huggingface.co") return null;

    const parts = parsed.pathname.split("/").filter(Boolean);
    // Expected: [owner, repo, "blob"|"resolve", revision, ...filePath]
    if (parts.length < 5) return null;
    const modeIdx = parts[2] === "blob" || parts[2] === "resolve" ? 2 : -1;
    if (modeIdx < 0) return null;

    const owner = parts[0];
    const repo = parts[1];
    const revision = parts[3];
    const fileParts = parts.slice(4);
    const hfPath = fileParts.map((seg) => decodeURIComponent(seg)).join("/");
    const filename = fileParts[fileParts.length - 1]
      ? decodeURIComponent(fileParts[fileParts.length - 1])
      : "";
    if (!filename || !HF_MODEL_EXT_RE.test(filename)) return null;

    const hfRepo = `${owner}/${repo}`;
    const resolveUrl = `https://huggingface.co/${owner}/${repo}/resolve/${encodeURIComponent(revision)}/${fileParts.join("/")}`;

    return {
      hfRepo,
      hfPath,
      filename,
      category: inferModelCategory(`${hfRepo}/${hfPath}`),
      revision,
      resolveUrl,
    };
  } catch {
    return null;
  }
}
