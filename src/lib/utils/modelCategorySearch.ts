export type ModelCategoryTag = {
  id: string;
  name: string;
  color: string;
};

export type ModelCategoryKind = "checkpoint" | "diffusion" | "lora";

export type ModelCategoriesState = {
  categories: ModelCategoryTag[];
  assignments: Record<string, string[]>;
};

export interface ParsedCategoryQuery {
  matchedCategoryIds: string[];
  remainingQuery: string;
  unknownTokens: string[];
}

export interface LoraAutocompleteContext {
  query: string;
  replaceStart: number;
  replaceEnd: number;
  hasTrailingWeight: boolean;
}

export interface LoraAutocompleteMatch {
  name: string;
  displayName: string;
  folder: string;
  categories: ModelCategoryTag[];
}

/**
 * Curated 10-color palette. Every hex color achieves WCAG AA (>= 4.5:1)
 * contrast against `#ffffff` or `#0a0a0a` via `categoryContrastText`.
 */
export const MODEL_CATEGORY_PALETTE = [
  "#dc2626", // Red (light text)
  "#f97316", // Orange (dark text)
  "#f59e0b", // Amber (dark text)
  "#22c55e", // Green (dark text)
  "#14b8a6", // Teal (dark text)
  "#0ea5e9", // Sky (dark text)
  "#2563eb", // Blue (light text)
  "#4f46e5", // Indigo (light text)
  "#9333ea", // Purple (light text)
  "#ec4899", // Pink (dark text)
] as const;

export const DEFAULT_CATEGORY_COLOR = MODEL_CATEGORY_PALETTE[7];

export function modelCategoryKey(kind: ModelCategoryKind, filename: string): string {
  return `${kind}:${filename.replace(/\\/g, "/")}`;
}

export function modelManagerTabToKind(tab: string): ModelCategoryKind | null {
  switch (tab) {
    case "checkpoints":
      return "checkpoint";
    case "diffusion_models":
      return "diffusion";
    case "loras":
      return "lora";
    default:
      return null;
  }
}

function parseHexRgb(hex: string): [number, number, number] | null {
  const clean = hex.trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{3}$/.test(clean)) {
    return [
      parseInt(clean[0] + clean[0], 16),
      parseInt(clean[1] + clean[1], 16),
      parseInt(clean[2] + clean[2], 16),
    ];
  }
  if (/^[0-9a-fA-F]{6}$/.test(clean)) {
    return [
      parseInt(clean.slice(0, 2), 16),
      parseInt(clean.slice(2, 4), 16),
      parseInt(clean.slice(4, 6), 16),
    ];
  }
  return null;
}

export function relativeLuminance(hex: string): number | null {
  const rgb = parseHexRgb(hex);
  if (!rgb) return null;
  const [r, g, b] = rgb.map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrastRatio(hexA: string, hexB: string): number {
  const lumA = relativeLuminance(hexA);
  const lumB = relativeLuminance(hexB);
  if (lumA === null || lumB === null) return 1;
  const lighter = Math.max(lumA, lumB);
  const darker = Math.min(lumA, lumB);
  return (lighter + 0.05) / (darker + 0.05);
}

export function categoryContrastText(hex: string): "#0a0a0a" | "#ffffff" {
  const lum = relativeLuminance(hex);
  if (lum === null) return "#ffffff";
  const whiteContrast = contrastRatio(hex, "#ffffff");
  const darkContrast = contrastRatio(hex, "#0a0a0a");
  return darkContrast > whiteContrast ? "#0a0a0a" : "#ffffff";
}

function normalizeToken(value: string): string {
  return value.trim().toLowerCase();
}

function slugifyToken(value: string): string {
  return normalizeToken(value).replace(/[\s_-]+/g, "-");
}

function resolveCategoryToken(
  token: string,
  categories: readonly ModelCategoryTag[],
): ModelCategoryTag | null {
  const norm = normalizeToken(token);
  if (!norm) return null;
  const slug = slugifyToken(token);

  // 1. Exact case-insensitive name match
  for (const cat of categories) {
    if (normalizeToken(cat.name) === norm) return cat;
  }
  // 2. Exact slug match (e.g. "character_style" or "character-style" -> "Character Style")
  if (slug) {
    for (const cat of categories) {
      if (slugifyToken(cat.name) === slug) return cat;
    }
  }
  // 3. Prefix case-insensitive name match
  for (const cat of categories) {
    if (normalizeToken(cat.name).startsWith(norm)) return cat;
  }
  // 4. Prefix slug match
  if (slug) {
    for (const cat of categories) {
      if (slugifyToken(cat.name).startsWith(slug)) return cat;
    }
  }
  return null;
}

/**
 * Extract `@name` tokens (`@"multi word"` or `@slug`) from a search query.
 * Only `@` at the start of the query or right after whitespace triggers a
 * category token; embedded `@` (e.g. `foo@bar`) stays in `remainingQuery`.
 */
export function parseCategoryQuery(
  rawQuery: string,
  categories: readonly ModelCategoryTag[],
): ParsedCategoryQuery {
  const matchedCategoryIds: string[] = [];
  const matchedSet = new Set<string>();
  const unknownTokens: string[] = [];
  const plainParts: string[] = [];

  const len = rawQuery.length;
  let i = 0;

  while (i < len) {
    while (i < len && /\s/.test(rawQuery[i])) i++;
    if (i >= len) break;

    if (rawQuery[i] === "@") {
      // Bare trailing `@` (mid-typing before first character): ignore cleanly.
      if (i + 1 >= len) {
        break;
      }
      // `@` followed immediately by whitespace is kept as a plain token.
      if (/\s/.test(rawQuery[i + 1])) {
        plainParts.push("@");
        i += 1;
        continue;
      }

      let token = "";
      if (rawQuery[i + 1] === '"') {
        const closeIdx = rawQuery.indexOf('"', i + 2);
        if (closeIdx === -1) {
          token = rawQuery.slice(i + 2).trim();
          i = len;
        } else {
          token = rawQuery.slice(i + 2, closeIdx).trim();
          i = closeIdx + 1;
        }
      } else {
        let end = i + 1;
        while (end < len && !/\s/.test(rawQuery[end])) end++;
        token = rawQuery.slice(i + 1, end).trim();
        i = end;
      }

      if (!token) continue;
      const hit = resolveCategoryToken(token, categories);
      if (hit) {
        if (!matchedSet.has(hit.id)) {
          matchedSet.add(hit.id);
          matchedCategoryIds.push(hit.id);
        }
      } else {
        unknownTokens.push(token);
      }
      continue;
    }

    let end = i;
    while (end < len && !/\s/.test(rawQuery[end])) end++;
    plainParts.push(rawQuery.slice(i, end));
    i = end;
  }

  return {
    matchedCategoryIds,
    remainingQuery: plainParts.join(" ").trim(),
    unknownTokens,
  };
}

export function matchesModelCategoryFilter(
  itemKey: string,
  assignments: Record<string, readonly string[]>,
  activeCategoryIds: readonly string[] | ReadonlySet<string>,
  parsedQuery: ParsedCategoryQuery,
  searchTexts?: string | readonly (string | null | undefined)[],
  options?: { uncategorizedOnly?: boolean; validCategoryIds?: ReadonlySet<string> },
): boolean {
  if (parsedQuery.unknownTokens.length > 0) return false;

  const itemIds = assignments[itemKey] ?? [];
  const itemIdSet = new Set(itemIds);

  if (options?.uncategorizedOnly) {
    const validCount = options.validCategoryIds
      ? itemIds.filter((id) => options.validCategoryIds!.has(id)).length
      : itemIds.length;
    if (validCount > 0) return false;
  }

  for (const id of activeCategoryIds) {
    if (!itemIdSet.has(id)) return false;
  }
  for (const id of parsedQuery.matchedCategoryIds) {
    if (!itemIdSet.has(id)) return false;
  }

  if (!parsedQuery.remainingQuery) return true;

  const haystack =
    searchTexts === undefined
      ? itemKey
      : typeof searchTexts === "string"
        ? searchTexts
        : searchTexts.filter((part): part is string => Boolean(part)).join(" ");
  const lower = haystack.toLowerCase();
  const terms = parsedQuery.remainingQuery.toLowerCase().split(/\s+/).filter(Boolean);
  return terms.every((term) => lower.includes(term));
}

export function sanitizeModelCategoriesState(raw: unknown): ModelCategoriesState {
  if (!raw || typeof raw !== "object") {
    return { categories: [], assignments: {} };
  }
  const obj = raw as { categories?: unknown; assignments?: unknown };
  const categories: ModelCategoryTag[] = [];
  const seenIds = new Set<string>();

  if (Array.isArray(obj.categories)) {
    for (const item of obj.categories) {
      if (!item || typeof item !== "object") continue;
      const rec = item as { id?: unknown; name?: unknown; color?: unknown };
      if (typeof rec.id !== "string" || !rec.id.trim()) continue;
      if (typeof rec.name !== "string" || !rec.name.trim()) continue;
      if (seenIds.has(rec.id)) continue;
      seenIds.add(rec.id);
      const color =
        typeof rec.color === "string" && /^#[0-9a-fA-F]{3,8}$/.test(rec.color.trim())
          ? rec.color.trim()
          : DEFAULT_CATEGORY_COLOR;
      categories.push({ id: rec.id, name: rec.name.trim(), color });
    }
  }

  const assignments: Record<string, string[]> = {};
  if (obj.assignments && typeof obj.assignments === "object" && !Array.isArray(obj.assignments)) {
    for (const [rawKey, rawIds] of Object.entries(obj.assignments as Record<string, unknown>)) {
      if (!Array.isArray(rawIds)) continue;
      const normKey = rawKey.replace(/\\/g, "/");
      const validIds: string[] = [];
      const seenItemIds = new Set<string>();
      for (const id of rawIds) {
        if (typeof id !== "string" || !seenIds.has(id) || seenItemIds.has(id)) continue;
        seenItemIds.add(id);
        validIds.push(id);
      }
      if (validIds.length > 0) {
        assignments[normKey] = validIds;
      }
    }
  }

  return { categories, assignments };
}

/**
 * Detect whether the prompt caret is inside `<lora:...` (before any `>` or
 * second `:`) so `<lora:` autocomplete can suggest LoRA files and categories.
 */
export function findLoraAutocompleteContext(
  text: string,
  caret: number,
): LoraAutocompleteContext | null {
  if (!text || caret < 6 || caret > text.length) return null;
  const before = text.slice(0, caret);
  const lowerBefore = before.toLowerCase();
  const openIdx = lowerBefore.lastIndexOf("<lora:");
  if (openIdx === -1) return null;
  // Ignore `:<lora:` emoticon escapes, matching PROMPT_LORA_TOKEN_REGEX.
  if (openIdx > 0 && before[openIdx - 1] === ":") return null;

  const between = before.slice(openIdx + 6);
  if (between.includes(">") || between.includes("\n") || between.includes(":")) {
    return null;
  }

  let replaceEnd = caret;
  let hasTrailingWeight = false;
  for (let i = caret; i < text.length; i++) {
    const ch = text[i];
    if (ch === "\n") break;
    if (ch === ":") {
      // Check if this closes with `>` on the same line.
      const gtIdx = text.indexOf(">", i + 1);
      const nlIdx = text.indexOf("\n", i + 1);
      if (gtIdx !== -1 && (nlIdx === -1 || gtIdx < nlIdx)) {
        replaceEnd = i;
        hasTrailingWeight = true;
      }
      break;
    }
    if (ch === ">") {
      replaceEnd = i + 1;
      break;
    }
  }

  return {
    query: between,
    replaceStart: openIdx,
    replaceEnd,
    hasTrailingWeight,
  };
}

export function formatLoraInsertion(loraName: string, hasTrailingWeight: boolean): string {
  return hasTrailingWeight ? `<lora:${loraName}` : `<lora:${loraName}:1>`;
}

export function splitLoraDisplay(filename: string): { displayName: string; folder: string } {
  const normalized = filename.replace(/\\/g, "/");
  const idx = normalized.lastIndexOf("/");
  const base = idx >= 0 ? normalized.slice(idx + 1) : normalized;
  const folder = idx >= 0 ? normalized.slice(0, idx) : "";
  return {
    displayName: base.replace(/\.(safetensors|ckpt|pt|pth|bin)$/i, ""),
    folder,
  };
}

export function filterLoraAutocomplete(
  loras: readonly string[],
  rawQuery: string,
  categories: readonly ModelCategoryTag[],
  assignments: Record<string, readonly string[]>,
  activeCategoryIds: readonly string[] = [],
  limit = 30,
): LoraAutocompleteMatch[] {
  const parsed = parseCategoryQuery(rawQuery, categories);
  if (parsed.unknownTokens.length > 0) return [];

  const catMap = new Map(categories.map((c) => [c.id, c]));
  const matches: LoraAutocompleteMatch[] = [];

  for (const lora of loras) {
    const key = modelCategoryKey("lora", lora);
    const assignedIds = assignments[key] ?? [];
    const assignedCats = assignedIds
      .map((id) => catMap.get(id))
      .filter((c): c is ModelCategoryTag => Boolean(c));
    const { displayName, folder } = splitLoraDisplay(lora);
    const searchTexts = [lora, displayName, folder, ...assignedCats.map((c) => c.name)];
    if (!matchesModelCategoryFilter(key, assignments, activeCategoryIds, parsed, searchTexts)) {
      continue;
    }
    matches.push({ name: lora, displayName, folder, categories: assignedCats });
  }

  const remainingLower = parsed.remainingQuery.toLowerCase();
  matches.sort((a, b) => {
    if (remainingLower) {
      const aPrefix = a.displayName.toLowerCase().startsWith(remainingLower) ? 0 : 1;
      const bPrefix = b.displayName.toLowerCase().startsWith(remainingLower) ? 0 : 1;
      if (aPrefix !== bPrefix) return aPrefix - bPrefix;
    }
    return a.displayName.localeCompare(b.displayName, undefined, { sensitivity: "base" });
  });

  return matches.slice(0, Math.max(1, limit));
}
