import type { CategoryThresholds, InterrogationResult, InterrogatorModelStatus, TagResult } from "../types/index.js";

export type TagCategory = "general" | "character" | "copyright" | "artist" | "meta" | "rating";

export interface ProcessedTag {
  name: string;
  confidence: number;
  category: TagCategory;
  whitelisted?: boolean;
}

export interface TaggerFormatSettings {
  thresholds: CategoryThresholds;
  booruFormat: boolean;
  removeUnderscores: boolean;
  useEscape: boolean;
  includeRanks: boolean;
  maxTags: number;
  whitelist: string;
  blacklist: string;
  randomize: boolean;
  filterLowConfSkinTags: boolean;
}

const LOW_CONF_SKIN_TAGS = new Set(["blue_skin", "colored_skin"]);

export const DEFAULT_CATEGORY_THRESHOLDS: CategoryThresholds = {
  general: 0.35,
  character: 0.85,
  copyright: 0.35,
  artist: 0.35,
  meta: 0.35,
  rating: 0.0,
};

export const DEFAULT_TAGGER_SETTINGS: TaggerFormatSettings = {
  thresholds: { ...DEFAULT_CATEGORY_THRESHOLDS },
  booruFormat: false,
  removeUnderscores: true,
  useEscape: false,
  includeRanks: false,
  maxTags: 0,
  whitelist: "",
  blacklist: "",
  randomize: false,
  filterLowConfSkinTags: true,
};

export function normalizeTagName(name: string): string {
  return name.trim().toLowerCase().replace(/ /g, "_");
}

export function parseTagList(raw: string | undefined): string[] {
  if (!raw) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of raw.split(",")) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    const norm = normalizeTagName(trimmed);
    if (!seen.has(norm)) {
      seen.add(norm);
      out.push(trimmed);
    }
  }
  return out;
}

export function formatTagName(
  name: string,
  settings: Pick<TaggerFormatSettings, "booruFormat" | "removeUnderscores" | "useEscape">,
): string {
  if (settings.booruFormat) {
    return name.trim().replace(/\s+/g, "_");
  }
  let out = name.trim();
  if (settings.removeUnderscores) {
    out = out.replace(/_/g, " ");
  }
  if (settings.useEscape) {
    out = out.replace(/[()]/g, "\\$&");
  }
  return out;
}

export function formatTagWithScore(
  name: string,
  confidence: number,
  settings: Pick<TaggerFormatSettings, "booruFormat" | "removeUnderscores" | "useEscape" | "includeRanks">,
): string {
  const formatted = formatTagName(name, settings);
  if (settings.includeRanks && !settings.booruFormat) {
    return `(${formatted}:${confidence.toFixed(2)})`;
  }
  return formatted;
}

/** Deterministic pseudo-random shuffle seeded by `seed`, or `Math.random` when omitted. */
function shuffleTags<T>(items: T[], rand: () => number = Math.random): T[] {
  const arr = [...items];
  for (let i = arr.length - 1; i > 0; i--) {
    const j = Math.floor(rand() * (i + 1));
    [arr[i], arr[j]] = [arr[j], arr[i]];
  }
  return arr;
}

export function buildProcessedTags(
  result: InterrogationResult | null,
  settings: TaggerFormatSettings,
  excludedSet: ReadonlySet<string> = new Set(),
  rand?: () => number,
): ProcessedTag[] {
  if (!result) return [];

  const blacklist = new Set(parseTagList(settings.blacklist).map(normalizeTagName));
  const rawWhitelist = parseTagList(settings.whitelist);
  const whitelistSet = new Set(rawWhitelist.map(normalizeTagName));
  const excludedNorms =
    excludedSet.size > 0 ? new Set(Array.from(excludedSet, normalizeTagName)) : null;

  const collect = (list: TagResult[] | undefined, category: TagCategory, threshold: number): ProcessedTag[] => {
    if (!list) return [];
    const out: ProcessedTag[] = [];
    for (const item of list) {
      const norm = normalizeTagName(item.name);
      if (category !== "rating" && item.confidence < threshold) continue;
      if (category === "rating" && threshold > 0 && item.confidence < threshold) continue;
      if (settings.filterLowConfSkinTags && LOW_CONF_SKIN_TAGS.has(norm) && item.confidence < 0.85) {
        continue;
      }
      if (blacklist.has(norm)) continue;
      if (excludedSet.has(item.name) || excludedNorms?.has(norm)) continue;
      out.push({ name: item.name, confidence: item.confidence, category });
    }
    return out;
  };

  // Whitelist tags prepended first, deduplicating against detected tags.
  const whitelisted: ProcessedTag[] = [];
  const emittedNorms = new Set<string>();
  for (const w of rawWhitelist) {
    const norm = normalizeTagName(w);
    if (blacklist.has(norm) || excludedSet.has(w) || excludedNorms?.has(norm)) continue;
    if (!emittedNorms.has(norm)) {
      emittedNorms.add(norm);
      whitelisted.push({ name: norm, confidence: 1.0, category: "general", whitelisted: true });
    }
  }

  let detected: ProcessedTag[] = [
    ...collect(result.character_tags, "character", settings.thresholds.character),
    ...collect(result.artist_tags, "artist", settings.thresholds.artist),
    ...collect(result.copyright_tags, "copyright", settings.thresholds.copyright),
    ...collect(result.general_tags, "general", settings.thresholds.general),
    ...collect(result.meta_tags, "meta", settings.thresholds.meta),
    ...(settings.thresholds.rating > 0
      ? collect(result.rating_tags, "rating", settings.thresholds.rating)
      : []),
  ];

  // Filter out tags already promoted by whitelist.
  detected = detected.filter((t) => {
    const norm = normalizeTagName(t.name);
    if (whitelistSet.has(norm) || emittedNorms.has(norm)) return false;
    emittedNorms.add(norm);
    return true;
  });

  if (settings.randomize) {
    detected = shuffleTags(detected, rand);
  } else {
    detected.sort((a, b) => b.confidence - a.confidence);
  }

  let combined = [...whitelisted, ...detected];
  if (settings.maxTags > 0 && combined.length > settings.maxTags) {
    combined = combined.slice(0, settings.maxTags);
  }
  return combined;
}

export function buildFormattedTagString(
  tags: ProcessedTag[],
  settings: Pick<TaggerFormatSettings, "booruFormat" | "removeUnderscores" | "useEscape" | "includeRanks">,
): string {
  const parts = tags
    .filter((t) => !(settings.booruFormat && t.category === "rating"))
    .map((t) =>
      t.whitelisted
        ? formatTagName(t.name, settings)
        : formatTagWithScore(t.name, t.confidence, settings),
    )
    .filter(Boolean);
  return parts.join(settings.booruFormat ? " " : ", ");
}

export function resolveThresholdsOnModelChange(
  model: Pick<InterrogatorModelStatus, "default_thresholds"> | undefined,
  current: CategoryThresholds,
  keepThresholds: boolean,
): CategoryThresholds {
  if (keepThresholds || !model) {
    return { ...current };
  }
  return { ...model.default_thresholds };
}
