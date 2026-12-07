import type {
  OutputImage,
  SemanticMapPoint,
  SemanticMatch,
} from "../types/index.js";

export interface MapViewport {
  width: number;
  height: number;
  panX: number;
  panY: number;
  zoom: number;
}

export interface SemanticFilterResult {
  filtered: OutputImage[];
  scoreByKey: Map<string, number>;
}

export function normalizeGalleryMatchKey(path: string): string {
  return path.replace(/\\/g, "/").replace(/^\.\//, "");
}

export function outputImageSemanticKey(image: Pick<OutputImage, "filename" | "gallery_filename">): string {
  return normalizeGalleryMatchKey(image.gallery_filename ?? image.filename);
}

/**
 * Filter `images` to entries returned by semantic search and sort descending by
 * similarity score (preserving original order on exact ties).
 */
export function applySemanticScores(
  images: OutputImage[],
  matches: SemanticMatch[],
): SemanticFilterResult {
  const scoreByKey = new Map<string, number>();
  for (const m of matches) {
    const key = normalizeGalleryMatchKey(m.path);
    const prev = scoreByKey.get(key);
    if (prev === undefined || m.score > prev) {
      scoreByKey.set(key, m.score);
    }
  }

  const ranked: Array<{ image: OutputImage; score: number; index: number }> = [];
  for (let i = 0; i < images.length; i += 1) {
    const img = images[i];
    const score = scoreByKey.get(outputImageSemanticKey(img));
    if (score !== undefined) {
      ranked.push({ image: img, score, index: i });
    }
  }

  ranked.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    return a.index - b.index;
  });

  return {
    filtered: ranked.map((r) => r.image),
    scoreByKey,
  };
}

export function formatSemanticScore(score: number): string {
  const clamped = Math.max(0, Math.min(1, Number.isFinite(score) ? score : 0));
  return `${Math.round(clamped * 100)}%`;
}

export function computeMapBaseScale(width: number, height: number, paddingPx = 44): number {
  const usableW = Math.max(40, width - paddingPx * 2);
  const usableH = Math.max(40, height - paddingPx * 2);
  return Math.min(usableW, usableH) / 2;
}

export function projectMapPoint(
  x: number,
  y: number,
  viewport: MapViewport,
  paddingPx = 44,
): { cx: number; cy: number } {
  const scale = computeMapBaseScale(viewport.width, viewport.height, paddingPx) * viewport.zoom;
  const cx = viewport.width / 2 + viewport.panX + x * scale;
  const cy = viewport.height / 2 + viewport.panY - y * scale;
  return { cx, cy };
}

export function screenToMapWorld(
  cx: number,
  cy: number,
  viewport: MapViewport,
  paddingPx = 44,
): { x: number; y: number } {
  const scale = computeMapBaseScale(viewport.width, viewport.height, paddingPx) * viewport.zoom;
  const safeScale = scale === 0 ? 1 : scale;
  return {
    x: (cx - viewport.width / 2 - viewport.panX) / safeScale,
    y: -(cy - viewport.height / 2 - viewport.panY) / safeScale,
  };
}

export function zoomAtCursor(
  viewport: MapViewport,
  cursorX: number,
  cursorY: number,
  zoomFactor: number,
  minZoom = 0.5,
  maxZoom = 24,
  paddingPx = 44,
): MapViewport {
  const world = screenToMapWorld(cursorX, cursorY, viewport, paddingPx);
  const nextZoom = Math.max(minZoom, Math.min(maxZoom, viewport.zoom * zoomFactor));
  const nextScale = computeMapBaseScale(viewport.width, viewport.height, paddingPx) * nextZoom;
  return {
    ...viewport,
    zoom: nextZoom,
    panX: cursorX - viewport.width / 2 - world.x * nextScale,
    panY: cursorY - viewport.height / 2 + world.y * nextScale,
  };
}

export function filterMapPointsByCluster(
  points: SemanticMapPoint[],
  activeClusterId: number | null,
): SemanticMapPoint[] {
  if (activeClusterId === null) return points;
  return points.filter((p) => p.cluster_id === activeClusterId);
}

export function hitTestMapPoint(
  points: SemanticMapPoint[],
  viewport: MapViewport,
  cursorX: number,
  cursorY: number,
  hitRadiusPx: number,
  activeClusterId: number | null = null,
  paddingPx = 44,
): SemanticMapPoint | null {
  const r2 = hitRadiusPx * hitRadiusPx;
  for (let i = points.length - 1; i >= 0; i -= 1) {
    const pt = points[i];
    if (activeClusterId !== null && pt.cluster_id !== activeClusterId) continue;
    const { cx, cy } = projectMapPoint(pt.x, pt.y, viewport, paddingPx);
    const dx = cursorX - cx;
    const dy = cursorY - cy;
    if (dx * dx + dy * dy <= r2) {
      return pt;
    }
  }
  return null;
}
