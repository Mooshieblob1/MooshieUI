export interface ModelLoraSnapshot {
  name: string;
  strength_model: number;
  strength_clip: number;
  enabled: boolean;
}

export interface ModelParamSnapshot {
  steps: number;
  cfg: number;
  sampler: string;
  scheduler: string;
  width: number;
  height: number;
  clipSkip?: number | null;
  fluxGuidance: number;
  vpredRescaleCfg: boolean;
  vpredRescaleCfgMultiplier: number;
  smartGuidance: boolean;
  nagEnabled: boolean;
  apgEnabled: boolean;
  easycacheEnabled: boolean;
  loras: ModelLoraSnapshot[];
  updatedAt: number;
}

export type ModelParamMemoryMap = Record<string, ModelParamSnapshot>;

export const MODEL_PARAM_MEMORY_STORAGE_KEY = "mooshieui.modelParamMemory.v1";
export const MODEL_PARAM_MEMORY_LIMIT = 200;

export function modelMemoryKey(params: {
  checkpoint?: string | null;
  useSplitModel?: boolean;
  diffusionModel?: string | null;
}): string | null {
  if (params.useSplitModel) {
    const dm = params.diffusionModel?.trim();
    if (dm) return `dm:${dm}`;
  }
  const cp = params.checkpoint?.trim();
  if (cp) return `cp:${cp}`;
  return null;
}

function isValidMemoryKey(key: string): boolean {
  return (
    (key.startsWith("cp:") && key.length > 3) ||
    (key.startsWith("dm:") && key.length > 3)
  );
}

function sanitizeLoras(raw: unknown): ModelLoraSnapshot[] {
  if (!Array.isArray(raw)) return [];
  const out: ModelLoraSnapshot[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") continue;
    const obj = item as Record<string, unknown>;
    const name = typeof obj.name === "string" ? obj.name.trim() : "";
    if (!name) continue;
    const strengthModel =
      typeof obj.strength_model === "number" && Number.isFinite(obj.strength_model)
        ? obj.strength_model
        : 1.0;
    const strengthClip =
      typeof obj.strength_clip === "number" && Number.isFinite(obj.strength_clip)
        ? obj.strength_clip
        : strengthModel;
    const enabled = typeof obj.enabled === "boolean" ? obj.enabled : true;
    out.push({
      name,
      strength_model: strengthModel,
      strength_clip: strengthClip,
      enabled,
    });
  }
  return out;
}

function sanitizeSnapshot(raw: unknown): ModelParamSnapshot | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;

  if (typeof obj.steps !== "number" || !Number.isFinite(obj.steps) || obj.steps <= 0) return null;
  if (typeof obj.cfg !== "number" || !Number.isFinite(obj.cfg) || obj.cfg < 0) return null;
  if (typeof obj.sampler !== "string" || !obj.sampler.trim()) return null;
  if (typeof obj.scheduler !== "string" || !obj.scheduler.trim()) return null;
  if (typeof obj.width !== "number" || !Number.isFinite(obj.width) || obj.width <= 0) return null;
  if (typeof obj.height !== "number" || !Number.isFinite(obj.height) || obj.height <= 0) return null;

  const clipSkip =
    typeof obj.clipSkip === "number" && Number.isFinite(obj.clipSkip)
      ? obj.clipSkip
      : obj.clipSkip === null
        ? null
        : undefined;

  const snap: ModelParamSnapshot = {
    steps: Math.round(obj.steps),
    cfg: obj.cfg,
    sampler: obj.sampler.trim(),
    scheduler: obj.scheduler.trim(),
    width: Math.round(obj.width),
    height: Math.round(obj.height),
    ...(clipSkip !== undefined ? { clipSkip } : {}),
    fluxGuidance:
      typeof obj.fluxGuidance === "number" && Number.isFinite(obj.fluxGuidance)
        ? obj.fluxGuidance
        : 3.5,
    vpredRescaleCfg:
      typeof obj.vpredRescaleCfg === "boolean" ? obj.vpredRescaleCfg : true,
    vpredRescaleCfgMultiplier:
      typeof obj.vpredRescaleCfgMultiplier === "number" &&
      Number.isFinite(obj.vpredRescaleCfgMultiplier)
        ? obj.vpredRescaleCfgMultiplier
        : 0.7,
    smartGuidance: typeof obj.smartGuidance === "boolean" ? obj.smartGuidance : false,
    nagEnabled: typeof obj.nagEnabled === "boolean" ? obj.nagEnabled : false,
    apgEnabled: typeof obj.apgEnabled === "boolean" ? obj.apgEnabled : false,
    easycacheEnabled:
      typeof obj.easycacheEnabled === "boolean" ? obj.easycacheEnabled : false,
    loras: sanitizeLoras(obj.loras),
    updatedAt:
      typeof obj.updatedAt === "number" && Number.isFinite(obj.updatedAt) && obj.updatedAt > 0
        ? obj.updatedAt
        : 0,
  };
  return snap;
}

export function trimModelParamMemory(
  map: ModelParamMemoryMap,
  limit: number = MODEL_PARAM_MEMORY_LIMIT,
): ModelParamMemoryMap {
  const cap = Math.max(1, Math.floor(limit));
  const entries = Object.entries(map).filter(([k, v]) => isValidMemoryKey(k) && !!v);
  if (entries.length <= cap) {
    const out: ModelParamMemoryMap = {};
    for (const [k, v] of entries) out[k] = v;
    return out;
  }
  entries.sort((a, b) => b[1].updatedAt - a[1].updatedAt);
  const out: ModelParamMemoryMap = {};
  for (const [k, v] of entries.slice(0, cap)) {
    out[k] = v;
  }
  return out;
}

export function parseModelParamMemory(
  raw: string | null | undefined,
  limit: number = MODEL_PARAM_MEMORY_LIMIT,
): ModelParamMemoryMap {
  if (!raw || typeof raw !== "string") return {};
  try {
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return {};
    const out: ModelParamMemoryMap = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      if (!isValidMemoryKey(key)) continue;
      const snap = sanitizeSnapshot(value);
      if (!snap) continue;
      out[key] = snap;
    }
    return trimModelParamMemory(out, limit);
  } catch {
    return {};
  }
}

export function upsertModelParamSnapshot(
  map: ModelParamMemoryMap,
  key: string,
  snapshot: Omit<ModelParamSnapshot, "updatedAt"> & { updatedAt?: number },
  limit: number = MODEL_PARAM_MEMORY_LIMIT,
  now: number = Date.now(),
): ModelParamMemoryMap {
  if (!isValidMemoryKey(key)) return map;
  const clean = sanitizeSnapshot({
    ...snapshot,
    updatedAt: snapshot.updatedAt ?? now,
  });
  if (!clean) return map;
  // Re-insert so iteration order mirrors recency alongside updatedAt.
  const next: ModelParamMemoryMap = {};
  for (const [existingKey, existingValue] of Object.entries(map)) {
    if (existingKey !== key) {
      next[existingKey] = existingValue;
    }
  }
  next[key] = clean;
  return trimModelParamMemory(next, limit);
}

export function getModelParamSnapshot(
  map: ModelParamMemoryMap,
  key: string | null | undefined,
): ModelParamSnapshot | null {
  if (!key || !isValidMemoryKey(key)) return null;
  return map[key] ?? null;
}

export function deleteModelParamSnapshot(
  map: ModelParamMemoryMap,
  key: string | null | undefined,
): ModelParamMemoryMap {
  if (!key || !(key in map)) return map;
  const next: ModelParamMemoryMap = { ...map };
  delete next[key];
  return next;
}

export function pruneMissingLoras<T extends ModelLoraSnapshot>(
  loras: readonly T[],
  availableLoras: readonly string[],
): { loras: T[]; pruned: string[] } {
  const cloned = loras.map((item) => ({ ...item }));
  if (availableLoras.length === 0) {
    // Keep saved LoRAs untouched if ComfyUI has not populated its LoRA list yet.
    return { loras: cloned, pruned: [] };
  }
  const available = new Set(availableLoras.map((n) => n.trim()).filter(Boolean));
  const kept: T[] = [];
  const pruned: string[] = [];
  for (const item of cloned) {
    if (available.has(item.name.trim())) {
      kept.push(item);
    } else {
      pruned.push(item.name);
    }
  }
  return { loras: kept, pruned };
}

export function readModelParamMemoryFromStorage(
  storageKey: string = MODEL_PARAM_MEMORY_STORAGE_KEY,
  limit: number = MODEL_PARAM_MEMORY_LIMIT,
): ModelParamMemoryMap {
  try {
    if (typeof localStorage === "undefined") return {};
    return parseModelParamMemory(localStorage.getItem(storageKey), limit);
  } catch {
    return {};
  }
}

export function writeModelParamMemoryToStorage(
  map: ModelParamMemoryMap,
  storageKey: string = MODEL_PARAM_MEMORY_STORAGE_KEY,
): void {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(storageKey, JSON.stringify(map));
  } catch {
    // Ignore storage quota or restricted context failures.
  }
}
