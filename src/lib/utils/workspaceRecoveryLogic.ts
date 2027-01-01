/**
 * Pure schema validation, size budgeting, and freshness helpers for
 * IndexedDB workspace recovery (ImageEditor and CanvasEditor).
 * Kept free of DOM/window/IndexedDB imports so Node test runners can test it directly.
 */

import {
  normalizeAdjustments,
  type Adjustments,
  type CountedOp,
  type EditOp,
} from "./imageEditorOps.js";
import type { GenerationMode } from "../types/index.js";

export const RECOVERY_SCHEMA_VERSION = 1;
export const RECOVERY_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000;
export const RECOVERY_MAX_BYTES = 128 * 1024 * 1024;

export const EDITOR_BLEND_MODES = [
  "normal",
  "darken",
  "multiply",
  "color-burn",
  "lighten",
  "screen",
  "color-dodge",
  "overlay",
  "soft-light",
  "hard-light",
  "difference",
  "hue",
  "saturation",
  "color",
  "luminosity",
] as const;

export type EditorBlendMode = (typeof EDITOR_BLEND_MODES)[number];
const BLEND_MODE_SET = new Set<string>(EDITOR_BLEND_MODES);

const VALID_COUNTED_OPS = new Set<CountedOp>([
  "brush",
  "eraser",
  "clone",
  "fill",
  "clear",
  "move",
  "text",
  "mask",
]);

const VALID_GENERATION_MODES = new Set<GenerationMode>([
  "txt2img",
  "img2img",
  "inpainting",
  "outpainting",
  "image_edit",
  "video",
]);

export interface EditorRecoveryTextSpec {
  text: string;
  font: string;
  size: number;
  bold: boolean;
  italic: boolean;
  color: string;
  x: number;
  y: number;
}

export interface EditorRecoveryLayerMeta {
  id: number;
  name: string;
  visible: boolean;
  opacity: number;
  blend: EditorBlendMode;
  maskOn: boolean;
  hasMask: boolean;
  isGuide?: boolean;
  text: EditorRecoveryTextSpec | null;
}

export interface EditorRecoveryControlNetReturn {
  slotId: string;
  label?: string;
}

export interface EditorRecoveryMeta {
  version: number;
  savedAt: number;
  name: string;
  docW: number;
  docH: number;
  activeId: number;
  adjustments: Adjustments;
  ops: EditOp[];
  sourceMetadata: Record<string, string> | null;
  editedFrom: string | null;
  generationMode?: GenerationMode;
  controlnetReturn: EditorRecoveryControlNetReturn | null;
  layers: EditorRecoveryLayerMeta[];
}

export interface EditorRecoverySummary {
  savedAt: number;
  name: string;
  docW: number;
  docH: number;
  layerCount: number;
}

export interface CanvasRecoveryLayerMeta {
  id: string;
  name: string;
  type: "raster" | "mask";
  visible: boolean;
  opacity: number;
  locked: boolean;
  order: number;
}

export interface CanvasRecoveryMeta {
  version: number;
  savedAt: number;
  canvasWidth: number;
  canvasHeight: number;
  mode: string;
  inpaintDrawMode: "mask" | "regular";
  layers: CanvasRecoveryLayerMeta[];
  activeLayerId: string | null;
  uploadedInputName: string | null;
  hasReferenceImage?: boolean;
}

export interface CanvasRecoverySummary {
  savedAt: number;
  canvasWidth: number;
  canvasHeight: number;
  layerCount: number;
  mode: string;
}

export interface RecoveryAge {
  unit: "just_now" | "minutes" | "hours" | "days";
  count: number;
}

export function isRecoveryFresh(
  savedAt: number,
  now = Date.now(),
  maxAgeMs = RECOVERY_MAX_AGE_MS,
): boolean {
  if (typeof savedAt !== "number" || !Number.isFinite(savedAt) || savedAt <= 0) {
    return false;
  }
  if (typeof now !== "number" || !Number.isFinite(now)) {
    return false;
  }
  if (typeof maxAgeMs !== "number" || !Number.isFinite(maxAgeMs) || maxAgeMs <= 0) {
    return false;
  }
  const age = now - savedAt;
  if (age < -60_000) return false;
  return age <= maxAgeMs;
}

export function estimateRecordBytes(
  blobs: readonly ({ size: number } | null | undefined)[],
): number {
  let total = 0;
  for (const blob of blobs) {
    if (blob && typeof blob.size === "number" && Number.isFinite(blob.size) && blob.size > 0) {
      total += blob.size;
    }
  }
  return total;
}

export function exceedsRecoveryBudget(
  blobs: readonly ({ size: number } | null | undefined)[],
  maxBytes = RECOVERY_MAX_BYTES,
): boolean {
  return estimateRecordBytes(blobs) > maxBytes;
}

export function formatRecoveryAge(savedAt: number, now = Date.now()): RecoveryAge {
  const diffMs = Math.max(0, now - savedAt);
  const minutes = Math.floor(diffMs / 60_000);
  if (minutes < 1) return { unit: "just_now", count: 0 };
  if (minutes < 60) return { unit: "minutes", count: minutes };
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return { unit: "hours", count: hours };
  return { unit: "days", count: Math.floor(hours / 24) };
}

function isPositiveInt(val: unknown): val is number {
  return typeof val === "number" && Number.isInteger(val) && val > 0;
}

function clamp(val: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, val));
}

function sanitizeTextSpec(raw: unknown): EditorRecoveryTextSpec | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  if (typeof obj.text !== "string") return null;
  if (typeof obj.font !== "string" || !obj.font.trim()) return null;
  if (typeof obj.size !== "number" || !Number.isFinite(obj.size) || obj.size <= 0) return null;
  if (typeof obj.color !== "string" || !obj.color.trim()) return null;
  if (typeof obj.x !== "number" || !Number.isFinite(obj.x)) return null;
  if (typeof obj.y !== "number" || !Number.isFinite(obj.y)) return null;
  return {
    text: obj.text.slice(0, 500),
    font: obj.font,
    size: clamp(Math.round(obj.size), 4, 2000),
    bold: Boolean(obj.bold),
    italic: Boolean(obj.italic),
    color: obj.color,
    x: obj.x,
    y: obj.y,
  };
}

function sanitizeOps(raw: unknown): EditOp[] {
  if (!Array.isArray(raw)) return [];
  const out: EditOp[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object" || Array.isArray(item)) continue;
    const obj = item as Record<string, unknown>;
    const op = obj.op;
    if (op === "crop" && isPositiveInt(obj.w) && isPositiveInt(obj.h)) {
      out.push({ op: "crop", w: obj.w, h: obj.h });
    } else if (op === "resize" && isPositiveInt(obj.w) && isPositiveInt(obj.h)) {
      out.push({ op: "resize", w: obj.w, h: obj.h });
    } else if (op === "rotate" && (obj.deg === 90 || obj.deg === -90)) {
      out.push({ op: "rotate", deg: obj.deg });
    } else if (op === "flip" && (obj.axis === "h" || obj.axis === "v")) {
      out.push({ op: "flip", axis: obj.axis });
    } else if (
      typeof op === "string" &&
      VALID_COUNTED_OPS.has(op as CountedOp) &&
      isPositiveInt(obj.n)
    ) {
      out.push({ op: op as CountedOp, n: obj.n });
    }
  }
  return out;
}

function sanitizeSourceMetadata(raw: unknown): Record<string, string> | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(raw as Record<string, unknown>)) {
    if (typeof v === "string") out[k] = v;
  }
  return Object.keys(out).length > 0 ? out : null;
}

function sanitizeControlNetReturn(raw: unknown): EditorRecoveryControlNetReturn | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  if (typeof obj.slotId !== "string" || !obj.slotId.trim()) return null;
  const result: EditorRecoveryControlNetReturn = { slotId: obj.slotId };
  if (typeof obj.label === "string" && obj.label.trim()) {
    result.label = obj.label;
  }
  return result;
}

export function sanitizeEditorRecoveryMeta(raw: unknown): EditorRecoveryMeta | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;

  if (obj.version !== RECOVERY_SCHEMA_VERSION) return null;
  if (typeof obj.savedAt !== "number" || !Number.isFinite(obj.savedAt) || obj.savedAt <= 0) {
    return null;
  }
  if (!isPositiveInt(obj.docW) || !isPositiveInt(obj.docH)) return null;
  if (!Array.isArray(obj.layers) || obj.layers.length === 0) return null;

  const layers: EditorRecoveryLayerMeta[] = [];
  for (const rawLayer of obj.layers) {
    if (!rawLayer || typeof rawLayer !== "object" || Array.isArray(rawLayer)) return null;
    const l = rawLayer as Record<string, unknown>;
    if (!isPositiveInt(l.id)) return null;
    if (typeof l.name !== "string" || !l.name.trim()) return null;
    const blend = typeof l.blend === "string" && BLEND_MODE_SET.has(l.blend)
      ? (l.blend as EditorBlendMode)
      : "normal";
    const opacityRaw = typeof l.opacity === "number" && Number.isFinite(l.opacity) ? l.opacity : 100;
    layers.push({
      id: l.id,
      name: l.name,
      visible: Boolean(l.visible),
      opacity: clamp(Math.round(opacityRaw), 0, 100),
      blend,
      maskOn: l.maskOn === undefined ? true : Boolean(l.maskOn),
      hasMask: Boolean(l.hasMask),
      ...(l.isGuide ? { isGuide: true } : {}),
      text: sanitizeTextSpec(l.text),
    });
  }

  const activeId = isPositiveInt(obj.activeId) && layers.some((l) => l.id === obj.activeId)
    ? obj.activeId
    : layers[layers.length - 1].id;

  const generationMode =
    typeof obj.generationMode === "string" &&
    VALID_GENERATION_MODES.has(obj.generationMode as GenerationMode)
      ? (obj.generationMode as GenerationMode)
      : undefined;

  return {
    version: RECOVERY_SCHEMA_VERSION,
    savedAt: obj.savedAt,
    name: typeof obj.name === "string" && obj.name.trim() ? obj.name : "image.png",
    docW: obj.docW,
    docH: obj.docH,
    activeId,
    adjustments: normalizeAdjustments(obj.adjustments),
    ops: sanitizeOps(obj.ops),
    sourceMetadata: sanitizeSourceMetadata(obj.sourceMetadata),
    editedFrom: typeof obj.editedFrom === "string" && obj.editedFrom.length > 0 ? obj.editedFrom : null,
    ...(generationMode ? { generationMode } : {}),
    controlnetReturn: sanitizeControlNetReturn(obj.controlnetReturn),
    layers,
  };
}

export function sanitizeCanvasRecoveryMeta(raw: unknown): CanvasRecoveryMeta | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;

  if (obj.version !== RECOVERY_SCHEMA_VERSION) return null;
  if (typeof obj.savedAt !== "number" || !Number.isFinite(obj.savedAt) || obj.savedAt <= 0) {
    return null;
  }
  if (!isPositiveInt(obj.canvasWidth) || !isPositiveInt(obj.canvasHeight)) return null;
  if (typeof obj.mode !== "string" || !obj.mode.trim()) return null;
  if (obj.inpaintDrawMode !== "mask" && obj.inpaintDrawMode !== "regular") return null;
  if (!Array.isArray(obj.layers) || obj.layers.length === 0) return null;

  const layers: CanvasRecoveryLayerMeta[] = [];
  for (const rawLayer of obj.layers) {
    if (!rawLayer || typeof rawLayer !== "object" || Array.isArray(rawLayer)) return null;
    const l = rawLayer as Record<string, unknown>;
    if (typeof l.id !== "string" || !l.id.trim()) return null;
    if (typeof l.name !== "string") return null;
    if (l.type !== "raster" && l.type !== "mask") return null;
    const opacityRaw = typeof l.opacity === "number" && Number.isFinite(l.opacity) ? l.opacity : 1;
    const orderRaw = typeof l.order === "number" && Number.isFinite(l.order) ? l.order : layers.length;
    layers.push({
      id: l.id,
      name: l.name,
      type: l.type,
      visible: Boolean(l.visible),
      opacity: clamp(opacityRaw, 0, 1),
      locked: Boolean(l.locked),
      order: orderRaw,
    });
  }

  const activeLayerId =
    typeof obj.activeLayerId === "string" && layers.some((l) => l.id === obj.activeLayerId)
      ? obj.activeLayerId
      : layers[0].id;

  return {
    version: RECOVERY_SCHEMA_VERSION,
    savedAt: obj.savedAt,
    canvasWidth: obj.canvasWidth,
    canvasHeight: obj.canvasHeight,
    mode: obj.mode,
    inpaintDrawMode: obj.inpaintDrawMode,
    layers,
    activeLayerId,
    uploadedInputName:
      typeof obj.uploadedInputName === "string" && obj.uploadedInputName.length > 0
        ? obj.uploadedInputName
        : null,
    ...(typeof obj.hasReferenceImage === "boolean" ? { hasReferenceImage: obj.hasReferenceImage } : {}),
  };
}

export function hasRecoverableCanvasContent(
  meta: CanvasRecoveryMeta,
  layerBlobSizes: readonly number[],
): boolean {
  if (!meta.layers.length || layerBlobSizes.length !== meta.layers.length) return false;
  return layerBlobSizes.some((size) => typeof size === "number" && Number.isFinite(size) && size > 0);
}
