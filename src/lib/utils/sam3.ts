/**
 * Shared SAM3 (Segment Anything Model 3) constants and canvas/mask utilities.
 */

export const SAM3_MODEL_SPEC = {
  filename: "sam3.1_multiplex_fp16.safetensors",
  url: "https://huggingface.co/Comfy-Org/sam3.1/resolve/main/checkpoints/sam3.1_multiplex_fp16.safetensors",
  category: "checkpoints",
  size: "~1.75 GB",
  sha256: "9ba99c92703c2e8b4f47de2d34a539bb8e18923049e238b780d70dbe6368eb03",
} as const;

export function hasSam3Checkpoint(checkpoints: readonly string[]): boolean {
  const target = SAM3_MODEL_SPEC.filename.toLowerCase();
  return checkpoints.some((entry) => {
    const base = entry.split(/[\\/]/).pop()?.toLowerCase() ?? "";
    return base === target;
  });
}

export function parseHexRgb(hex: string): { r: number; g: number; b: number } {
  const clean = hex.replace("#", "").trim();
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((ch) => ch + ch)
          .join("")
      : clean;
  const num = Number.parseInt(full, 16);
  if (!Number.isFinite(num)) return { r: 255, g: 51, b: 51 };
  return {
    r: (num >> 16) & 255,
    g: (num >> 8) & 255,
    b: num & 255,
  };
}

/**
 * Decode a base64 PNG string into an HTMLImageElement.
 */
export function loadBase64PngImage(base64: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("Failed to decode SAM3 mask image"));
    img.src = base64.startsWith("data:") ? base64 : `data:image/png;base64,${base64}`;
  });
}

/**
 * Build a document-sized RGBA mask canvas (white RGB, alpha = mask intensity)
 * from a ComfyUI `MaskToImage` PNG (white-on-black grayscale RGB).
 */
export async function decodeSam3MaskToAlphaCanvas(
  maskBase64: string,
  targetWidth: number,
  targetHeight: number,
  inverted: boolean,
): Promise<HTMLCanvasElement> {
  const img = await loadBase64PngImage(maskBase64);
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(targetWidth));
  canvas.height = Math.max(1, Math.round(targetHeight));
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("Canvas 2D context unavailable");

  ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
  const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
  const data = imgData.data;
  for (let i = 0; i < data.length; i += 4) {
    const lum = data[i];
    const value = inverted ? 255 - lum : lum;
    data[i] = 255;
    data[i + 1] = 255;
    data[i + 2] = 255;
    data[i + 3] = value;
  }
  ctx.putImageData(imgData, 0, 0);
  return canvas;
}

/**
 * Tint an alpha mask canvas with a display color and opacity for preview overlays.
 */
export function tintAlphaMaskCanvas(
  alphaMask: HTMLCanvasElement,
  colorHex: string,
  opacity: number,
): HTMLCanvasElement {
  const out = document.createElement("canvas");
  out.width = alphaMask.width;
  out.height = alphaMask.height;
  const srcCtx = alphaMask.getContext("2d", { willReadFrequently: true });
  const dstCtx = out.getContext("2d");
  if (!srcCtx || !dstCtx) return out;

  const srcData = srcCtx.getImageData(0, 0, alphaMask.width, alphaMask.height);
  const dstData = dstCtx.createImageData(alphaMask.width, alphaMask.height);
  const s = srcData.data;
  const d = dstData.data;
  const { r, g, b } = parseHexRgb(colorHex);
  const alphaScale = Math.max(0, Math.min(1, opacity));

  for (let i = 0; i < s.length; i += 4) {
    const a = s[i + 3];
    if (a > 8) {
      d[i] = r;
      d[i + 1] = g;
      d[i + 2] = b;
      d[i + 3] = Math.round(a * alphaScale);
    }
  }
  dstCtx.putImageData(dstData, 0, 0);
  return out;
}

export interface BoundarySegment {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

/**
 * Extract coalesced pixel-boundary line segments around a binary mask so a
 * selection with arbitrary islands and holes renders crisp marching ants.
 */
export function maskBoundarySegments(
  isInside: (x: number, y: number) => boolean,
  width: number,
  height: number,
): BoundarySegment[] {
  const segments: BoundarySegment[] = [];
  if (width <= 0 || height <= 0) return segments;

  const grid = new Uint8Array(width * height);
  for (let y = 0; y < height; y++) {
    const rowOffset = y * width;
    for (let x = 0; x < width; x++) {
      if (isInside(x, y)) grid[rowOffset + x] = 1;
    }
  }

  // Horizontal top & bottom edges (coalesced per row).
  for (let y = 0; y < height; y++) {
    const rowOffset = y * width;
    let topStart = -1;
    let botStart = -1;
    for (let x = 0; x <= width; x++) {
      const cur = x < width && grid[rowOffset + x] === 1;
      const above = cur && y > 0 && grid[(y - 1) * width + x] === 1;
      const below = cur && y + 1 < height && grid[(y + 1) * width + x] === 1;

      const needTop = cur && !above;
      if (needTop && topStart === -1) topStart = x;
      else if (!needTop && topStart !== -1) {
        segments.push({ x1: topStart, y1: y, x2: x, y2: y });
        topStart = -1;
      }

      const needBot = cur && !below;
      if (needBot && botStart === -1) botStart = x;
      else if (!needBot && botStart !== -1) {
        segments.push({ x1: botStart, y1: y + 1, x2: x, y2: y + 1 });
        botStart = -1;
      }
    }
  }

  // Vertical left & right edges (coalesced per column).
  for (let x = 0; x < width; x++) {
    let leftStart = -1;
    let rightStart = -1;
    for (let y = 0; y <= height; y++) {
      const cur = y < height && grid[y * width + x] === 1;
      const left = cur && x > 0 && grid[y * width + (x - 1)] === 1;
      const right = cur && x + 1 < width && grid[y * width + (x + 1)] === 1;

      const needLeft = cur && !left;
      if (needLeft && leftStart === -1) leftStart = y;
      else if (!needLeft && leftStart !== -1) {
        segments.push({ x1: x, y1: leftStart, x2: x, y2: y });
        leftStart = -1;
      }

      const needRight = cur && !right;
      if (needRight && rightStart === -1) rightStart = y;
      else if (!needRight && rightStart !== -1) {
        segments.push({ x1: x + 1, y1: rightStart, x2: x + 1, y2: y });
        rightStart = -1;
      }
    }
  }

  return segments;
}

/**
 * Build a Path2D outline and tight bounding box from an alpha mask canvas.
 */
export function buildAlphaMaskOutline(
  alphaCanvas: HTMLCanvasElement,
  threshold = 128,
): { outline: Path2D; bounds: { x: number; y: number; w: number; h: number } | null } {
  const { width, height } = alphaCanvas;
  const ctx = alphaCanvas.getContext("2d", { willReadFrequently: true });
  const path = new Path2D();
  if (!ctx || width <= 0 || height <= 0) return { outline: path, bounds: null };

  const data = ctx.getImageData(0, 0, width, height).data;
  let minX = width;
  let minY = height;
  let maxX = -1;
  let maxY = -1;

  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (data[(y * width + x) * 4 + 3] >= threshold) {
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
        if (y < minY) minY = y;
        if (y > maxY) maxY = y;
      }
    }
  }

  if (maxX < minX || maxY < minY) {
    return { outline: path, bounds: null };
  }

  const segments = maskBoundarySegments(
    (x, y) => data[(y * width + x) * 4 + 3] >= threshold,
    width,
    height,
  );
  for (const seg of segments) {
    path.moveTo(seg.x1, seg.y1);
    path.lineTo(seg.x2, seg.y2);
  }

  return {
    outline: path,
    bounds: { x: minX, y: minY, w: maxX - minX + 1, h: maxY - minY + 1 },
  };
}
