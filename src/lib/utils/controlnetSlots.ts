import type { ControlNetPayload } from "../types/index.js";

export const MAX_CONTROLNET_SLOTS = 4;

export type ControlNetSlotMode = "preset" | "custom";

export interface ControlNetSlot {
  id: string;
  enabled: boolean;
  mode: ControlNetSlotMode;
  preset: string | null;
  model: string | null;
  preprocessor: string | null;
  image: string | null;
  imagePreviewUrl: string | null;
  strength: number;
  startPercent: number;
  endPercent: number;
}

export interface PersistedControlNetSlot {
  enabled: boolean;
  mode: ControlNetSlotMode;
  preset: string | null;
  model: string | null;
  preprocessor: string | null;
  strength: number;
  startPercent: number;
  endPercent: number;
}

let nextSlotSeq = 1;

function nextSlotId(): string {
  const seq = nextSlotSeq;
  nextSlotSeq += 1;
  return `cn_${seq}`;
}

function clampFinite(value: unknown, min: number, max: number, fallback: number): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return fallback;
  return Math.max(min, Math.min(max, value));
}

function nullableString(value: unknown): string | null {
  return typeof value === "string" && value.length > 0 ? value : null;
}

export function createControlNetSlot(
  overrides: Partial<ControlNetSlot> = {},
): ControlNetSlot {
  return {
    id: overrides.id && overrides.id.length > 0 ? overrides.id : nextSlotId(),
    enabled: Boolean(overrides.enabled ?? false),
    mode: overrides.mode === "custom" ? "custom" : "preset",
    preset: nullableString(overrides.preset),
    model: nullableString(overrides.model),
    preprocessor: nullableString(overrides.preprocessor),
    image: nullableString(overrides.image),
    imagePreviewUrl: nullableString(overrides.imagePreviewUrl),
    strength: clampFinite(overrides.strength, 0, 4, 1.0),
    startPercent: clampFinite(overrides.startPercent, 0, 1, 0.0),
    endPercent: clampFinite(overrides.endPercent, 0, 1, 1.0),
  };
}

export function normalizeControlNetSlots(
  savedSlots: unknown,
  legacy?: {
    enabled?: unknown;
    mode?: unknown;
    preset?: unknown;
    model?: unknown;
    preprocessor?: unknown;
    strength?: unknown;
    startPercent?: unknown;
    endPercent?: unknown;
  } | null,
): ControlNetSlot[] {
  if (Array.isArray(savedSlots) && savedSlots.length > 0) {
    const out: ControlNetSlot[] = [];
    for (const entry of savedSlots.slice(0, MAX_CONTROLNET_SLOTS)) {
      if (!entry || typeof entry !== "object") continue;
      const obj = entry as Record<string, unknown>;
      out.push(
        createControlNetSlot({
          enabled: Boolean(obj.enabled),
          mode: obj.mode === "custom" ? "custom" : "preset",
          preset: nullableString(obj.preset),
          model: nullableString(obj.model),
          preprocessor: nullableString(obj.preprocessor),
          strength: clampFinite(obj.strength, 0, 4, 1.0),
          startPercent: clampFinite(obj.startPercent, 0, 1, 0.0),
          endPercent: clampFinite(obj.endPercent, 0, 1, 1.0),
        }),
      );
    }
    if (out.length > 0) return out;
  }

  return [
    createControlNetSlot({
      enabled: Boolean(legacy?.enabled ?? false),
      mode: legacy?.mode === "custom" ? "custom" : "preset",
      preset: nullableString(legacy?.preset),
      model: nullableString(legacy?.model),
      preprocessor: nullableString(legacy?.preprocessor),
      strength: clampFinite(legacy?.strength, 0, 4, 1.0),
      startPercent: clampFinite(legacy?.startPercent, 0, 1, 0.0),
      endPercent: clampFinite(legacy?.endPercent, 0, 1, 1.0),
    }),
  ];
}

export function serializeControlNetSlots(
  slots: readonly ControlNetSlot[],
): PersistedControlNetSlot[] {
  return slots.slice(0, MAX_CONTROLNET_SLOTS).map((slot) => ({
    enabled: Boolean(slot.enabled),
    mode: slot.mode === "custom" ? "custom" : "preset",
    preset: slot.preset,
    model: slot.model,
    preprocessor: slot.preprocessor,
    strength: clampFinite(slot.strength, 0, 4, 1.0),
    startPercent: clampFinite(slot.startPercent, 0, 1, 0.0),
    endPercent: clampFinite(slot.endPercent, 0, 1, 1.0),
  }));
}

export function countEnabledControlNetSlots(
  slots: readonly ControlNetSlot[],
): number {
  let count = 0;
  for (const slot of slots) {
    if (slot.enabled) count += 1;
  }
  return Math.min(count, MAX_CONTROLNET_SLOTS);
}

export function toActiveControlNetPayloads(
  slots: readonly ControlNetSlot[],
): ControlNetPayload[] {
  const payloads: ControlNetPayload[] = [];
  for (const slot of slots) {
    if (!slot.enabled) continue;
    payloads.push({
      enabled: true,
      preset: slot.mode === "preset" ? slot.preset : null,
      controlnet_model: slot.model,
      preprocessor: slot.preprocessor,
      image: slot.image,
      strength: clampFinite(slot.strength, 0, 4, 1.0),
      start_percent: clampFinite(slot.startPercent, 0, 1, 0.0),
      end_percent: clampFinite(slot.endPercent, 0, 1, 1.0),
    });
    if (payloads.length >= MAX_CONTROLNET_SLOTS) break;
  }
  return payloads;
}
