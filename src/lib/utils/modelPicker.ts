import { estimateComfyImageUsd, type ComfyPartnerImageSpec } from "./comfyImageModels.js";
import {
  matchesModelCategoryFilter,
  modelCategoryKey,
  parseCategoryQuery,
  type ModelCategoryKind,
  type ModelCategoryTag,
} from "./modelCategorySearch.js";
import { formatUsd } from "./openrouterUi.js";

export type ModelPickerSource = "local" | "download" | "comfy" | "novelai";
export type ModelPickerTab = "all" | ModelPickerSource;
export type ModelPickerKind =
  | "checkpoint"
  | "diffusion"
  | "recommended"
  | "comfy_partner"
  | "novelai";

export interface ModelPickerEntry {
  key: string;
  source: ModelPickerSource;
  kind: ModelPickerKind;
  label: string;
  folder?: string;
  value: string;
  installed: boolean;
  localOnly?: boolean;
  size?: string;
  gateHint?: string;
  noticeKey?: string;
  adult?: boolean;
  beta?: boolean;
  supportsEdit?: boolean;
  costLabel?: string;
  isDiffusion?: boolean;
  isCurated?: boolean;
  categoryKind?: Extract<ModelCategoryKind, "checkpoint" | "diffusion">;
  categoryFilename?: string;
}

export interface ModelPickerCategoryFilter {
  categories: readonly ModelCategoryTag[];
  assignments: Record<string, readonly string[]>;
  activeCategoryIds: readonly string[];
  uncategorizedOnly?: boolean;
}

export const MODEL_PICKER_RECENTS_KEY = "mooshieui.modelPicker.recents.v1";
export const MODEL_PICKER_PINS_KEY = "mooshieui.modelPicker.pins.v1";

const SOURCE_ORDER: readonly ModelPickerSource[] = ["local", "novelai", "comfy", "download"];

export function splitModelPath(raw: string): { name: string; folder?: string } {
  const normalized = raw.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
  if (!normalized) return { name: raw };
  const idx = normalized.lastIndexOf("/");
  if (idx === -1) return { name: normalized };
  const folder = normalized.slice(0, idx);
  const name = normalized.slice(idx + 1);
  return folder ? { name: name || normalized, folder } : { name: normalized };
}

export function formatPartnerEntryCost(
  spec: ComfyPartnerImageSpec,
  gpuSecLabel: string,
): string {
  const usd = estimateComfyImageUsd(
    spec.id,
    spec.defaultResolution,
    spec.defaultQuality,
    1,
  );
  return usd !== null ? `~${formatUsd(usd)}` : gpuSecLabel;
}

export function matchesModelQuery(
  entry: ModelPickerEntry,
  query: string,
  categoryFilter?: ModelPickerCategoryFilter,
): boolean {
  if (!categoryFilter) {
    const terms = query
      .trim()
      .toLowerCase()
      .split(/\s+/)
      .filter(Boolean);
    if (terms.length === 0) return true;
    const haystack = [entry.label, entry.folder ?? "", entry.value, entry.gateHint ?? ""]
      .join(" ")
      .toLowerCase();
    return terms.every((t) => haystack.includes(t));
  }

  const parsed = parseCategoryQuery(query, categoryFilter.categories);
  const validIds = new Set(categoryFilter.categories.map((c) => c.id));
  const searchTexts = [entry.label, entry.folder ?? "", entry.value, entry.gateHint ?? ""];

  if (entry.categoryKind && entry.categoryFilename) {
    const key = modelCategoryKey(entry.categoryKind, entry.categoryFilename);
    return matchesModelCategoryFilter(
      key,
      categoryFilter.assignments,
      categoryFilter.activeCategoryIds,
      parsed,
      searchTexts,
      {
        uncategorizedOnly: categoryFilter.uncategorizedOnly,
        validCategoryIds: validIds,
      },
    );
  }

  if (
    categoryFilter.uncategorizedOnly ||
    categoryFilter.activeCategoryIds.length > 0 ||
    parsed.matchedCategoryIds.length > 0 ||
    parsed.unknownTokens.length > 0
  ) {
    return false;
  }

  if (!parsed.remainingQuery) return true;
  const haystack = searchTexts.join(" ").toLowerCase();
  const terms = parsed.remainingQuery.toLowerCase().split(/\s+/).filter(Boolean);
  return terms.every((t) => haystack.includes(t));
}

export function filterModelEntries(
  entries: readonly ModelPickerEntry[],
  tab: ModelPickerTab,
  query: string,
  folderFilter: string | null = null,
  categoryFilter?: ModelPickerCategoryFilter,
): ModelPickerEntry[] {
  return entries.filter((entry) => {
    if (tab !== "all" && entry.source !== tab) return false;
    if (tab === "local" && folderFilter && entry.folder !== folderFilter) return false;
    return matchesModelQuery(entry, query, categoryFilter);
  });
}

export function countByTab(
  entries: readonly ModelPickerEntry[],
  query: string,
  categoryFilter?: ModelPickerCategoryFilter,
): Record<ModelPickerTab, number> {
  const counts: Record<ModelPickerTab, number> = {
    all: 0,
    local: 0,
    download: 0,
    comfy: 0,
    novelai: 0,
  };
  for (const entry of entries) {
    if (!matchesModelQuery(entry, query, categoryFilter)) continue;
    counts.all += 1;
    counts[entry.source] += 1;
  }
  return counts;
}

export function groupEntriesBySource(
  entries: readonly ModelPickerEntry[],
): { source: ModelPickerSource; items: ModelPickerEntry[] }[] {
  const buckets: Record<ModelPickerSource, ModelPickerEntry[]> = {
    local: [],
    novelai: [],
    comfy: [],
    download: [],
  };
  for (const entry of entries) {
    buckets[entry.source].push(entry);
  }
  return SOURCE_ORDER.filter((source) => buckets[source].length > 0).map((source) => ({
    source,
    items: buckets[source],
  }));
}

export function extractLocalFolders(entries: readonly ModelPickerEntry[]): string[] {
  const seen = new Set<string>();
  for (const entry of entries) {
    if (entry.source === "local" && entry.folder) {
      seen.add(entry.folder);
    }
  }
  return [...seen].sort((a, b) => a.localeCompare(b));
}

export function recordRecentKey(
  recents: readonly string[],
  key: string,
  max = 6,
): string[] {
  if (!key) return [...recents];
  const next = [key, ...recents.filter((k) => k !== key)];
  return next.slice(0, Math.max(1, max));
}

export function togglePinnedKey(pins: readonly string[], key: string): string[] {
  if (!key) return [...pins];
  if (pins.includes(key)) {
    return pins.filter((k) => k !== key);
  }
  return [key, ...pins];
}

export function resolveQuickEntries(
  entries: readonly ModelPickerEntry[],
  pins: readonly string[],
  recents: readonly string[],
  maxRecents = 5,
): { pinned: ModelPickerEntry[]; recent: ModelPickerEntry[] } {
  const byKey = new Map(entries.map((e) => [e.key, e]));
  const pinned: ModelPickerEntry[] = [];
  const pinnedKeys = new Set<string>();
  for (const k of pins) {
    const found = byKey.get(k);
    if (found && !pinnedKeys.has(k)) {
      pinned.push(found);
      pinnedKeys.add(k);
    }
  }
  const recent: ModelPickerEntry[] = [];
  const seenRecent = new Set<string>();
  for (const k of recents) {
    if (pinnedKeys.has(k) || seenRecent.has(k)) continue;
    const found = byKey.get(k);
    if (found) {
      recent.push(found);
      seenRecent.add(k);
      if (recent.length >= maxRecents) break;
    }
  }
  return { pinned, recent };
}
