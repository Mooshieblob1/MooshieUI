export type CommandPaletteGroup = "navigate" | "model" | "library" | "action";

export const COMMAND_PALETTE_GROUP_ORDER: readonly CommandPaletteGroup[] = [
  "navigate",
  "model",
  "library",
  "action",
];

export type CommandPaletteActionKind =
  | "navigate"
  | "switch_model"
  | "library_character"
  | "library_style"
  | "library_chunk"
  | "library_profile"
  | "action_generate"
  | "action_cancel"
  | "action_random_seed"
  | "action_toggle_logs"
  | "action_open_image_map"
  | "action_toggle_theme"
  | "action_shortcuts";

export interface CommandPaletteItem {
  id: string;
  group: CommandPaletteGroup;
  label: string;
  subtitle?: string;
  keywords?: string;
  shortcut?: string;
  badge?: string;
  active?: boolean;
  disabled?: boolean;
  kind: CommandPaletteActionKind;
  payload?: string;
}

export interface PalettePageSource {
  id: string;
  label: string;
  keywords?: string;
  active?: boolean;
}

export interface PaletteModelSource {
  key: string;
  label: string;
  subtitle?: string;
  badge?: string;
  active?: boolean;
}

export interface PaletteLibraryEntrySource {
  id: string;
  label: string;
  subtitle?: string;
  active?: boolean;
  badge?: string;
}

export interface PaletteActionSource {
  id: string;
  kind: Exclude<
    CommandPaletteActionKind,
    "navigate" | "switch_model" | "library_character" | "library_style" | "library_chunk" | "library_profile"
  >;
  label: string;
  subtitle?: string;
  keywords?: string;
  shortcut?: string;
  disabled?: boolean;
  active?: boolean;
}

export interface PaletteSources {
  pages: readonly PalettePageSource[];
  models: readonly PaletteModelSource[];
  characters: readonly PaletteLibraryEntrySource[];
  styles: readonly PaletteLibraryEntrySource[];
  chunks: readonly PaletteLibraryEntrySource[];
  profiles: readonly PaletteLibraryEntrySource[];
  actions: readonly PaletteActionSource[];
}

export function buildPaletteItems(sources: PaletteSources): CommandPaletteItem[] {
  const items: CommandPaletteItem[] = [];

  for (const page of sources.pages) {
    items.push({
      id: `nav:${page.id}`,
      group: "navigate",
      label: page.label,
      keywords: page.keywords,
      active: page.active,
      kind: "navigate",
      payload: page.id,
    });
  }

  for (const model of sources.models) {
    items.push({
      id: `model:${model.key}`,
      group: "model",
      label: model.label,
      subtitle: model.subtitle,
      badge: model.badge,
      active: model.active,
      kind: "switch_model",
      payload: model.key,
    });
  }

  for (const charEntry of sources.characters) {
    items.push({
      id: `lib:char:${charEntry.id}`,
      group: "library",
      label: charEntry.label,
      subtitle: charEntry.subtitle,
      badge: charEntry.badge,
      active: charEntry.active,
      kind: "library_character",
      payload: charEntry.id,
    });
  }

  for (const styleEntry of sources.styles) {
    items.push({
      id: `lib:style:${styleEntry.id}`,
      group: "library",
      label: styleEntry.label,
      subtitle: styleEntry.subtitle,
      badge: styleEntry.badge,
      active: styleEntry.active,
      kind: "library_style",
      payload: styleEntry.id,
    });
  }

  for (const chunkEntry of sources.chunks) {
    items.push({
      id: `lib:chunk:${chunkEntry.id}`,
      group: "library",
      label: chunkEntry.label,
      subtitle: chunkEntry.subtitle,
      badge: chunkEntry.badge,
      active: chunkEntry.active,
      kind: "library_chunk",
      payload: chunkEntry.id,
    });
  }

  for (const profileEntry of sources.profiles) {
    items.push({
      id: `lib:profile:${profileEntry.id}`,
      group: "library",
      label: profileEntry.label,
      subtitle: profileEntry.subtitle,
      badge: profileEntry.badge,
      active: profileEntry.active,
      kind: "library_profile",
      payload: profileEntry.id,
    });
  }

  for (const action of sources.actions) {
    items.push({
      id: `act:${action.id}`,
      group: "action",
      label: action.label,
      subtitle: action.subtitle,
      keywords: action.keywords,
      shortcut: action.shortcut,
      disabled: action.disabled,
      active: action.active,
      kind: action.kind,
      payload: action.id,
    });
  }

  return items;
}

function isWordBoundary(text: string, index: number): boolean {
  if (index <= 0) return true;
  const prev = text.charCodeAt(index - 1);
  // space, underscore, hyphen, slash, colon, dot
  return (
    prev === 32 ||
    prev === 95 ||
    prev === 45 ||
    prev === 47 ||
    prev === 58 ||
    prev === 46
  );
}

function scoreSubsequence(haystack: string, needle: string): number | null {
  let qi = 0;
  let score = 0;
  let prevMatch = -2;
  for (let hi = 0; hi < haystack.length && qi < needle.length; hi++) {
    if (haystack[hi] === needle[qi]) {
      score += 10;
      if (hi === prevMatch + 1) score += 12;
      if (isWordBoundary(haystack, hi)) score += 8;
      prevMatch = hi;
      qi++;
    }
  }
  if (qi < needle.length) return null;
  // Slightly prefer tighter matches over long noisy haystacks.
  return Math.max(5, score - Math.floor((haystack.length - needle.length) * 0.25));
}

function scoreSingleTerm(
  term: string,
  labelLower: string,
  subtitleLower: string,
  keywordsLower: string,
): number | null {
  if (labelLower === term) return 300;
  if (labelLower.startsWith(term)) return 220;

  const labelIdx = labelLower.indexOf(term);
  if (labelIdx !== -1) {
    return isWordBoundary(labelLower, labelIdx) ? 160 : 120;
  }

  const labelSubseq = scoreSubsequence(labelLower, term);
  if (labelSubseq !== null) {
    return 40 + Math.min(60, labelSubseq);
  }

  if (subtitleLower && subtitleLower.includes(term)) {
    return 35;
  }

  if (keywordsLower && keywordsLower.includes(term)) {
    return 25;
  }

  return null;
}

export function scoreFuzzyMatch(
  query: string,
  item: Pick<CommandPaletteItem, "label" | "subtitle" | "keywords">,
): number | null {
  const trimmed = query.trim().toLowerCase();
  if (!trimmed) return 0;

  const terms = trimmed.split(/\s+/).filter(Boolean);
  if (terms.length === 0) return 0;

  const labelLower = item.label.toLowerCase();
  const subtitleLower = item.subtitle?.toLowerCase() ?? "";
  const keywordsLower = item.keywords?.toLowerCase() ?? "";

  let total = 0;
  for (const term of terms) {
    const score = scoreSingleTerm(term, labelLower, subtitleLower, keywordsLower);
    if (score === null) return null;
    total += score;
  }

  if (terms.length > 1 && labelLower.startsWith(trimmed)) {
    total += 80;
  }
  return total;
}

export function filterPaletteItems<T extends CommandPaletteItem>(
  items: readonly T[],
  query: string,
): T[] {
  const trimmed = query.trim();
  if (!trimmed) return [...items];

  const scored: Array<{ item: T; score: number; index: number }> = [];
  for (let index = 0; index < items.length; index++) {
    const item = items[index];
    const score = scoreFuzzyMatch(trimmed, item);
    if (score !== null) {
      scored.push({ item, score, index });
    }
  }

  scored.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    const ga = COMMAND_PALETTE_GROUP_ORDER.indexOf(a.item.group);
    const gb = COMMAND_PALETTE_GROUP_ORDER.indexOf(b.item.group);
    if (ga !== gb) return ga - gb;
    return a.index - b.index;
  });

  return scored.map((entry) => entry.item);
}

export function groupPaletteItems<T extends CommandPaletteItem>(
  items: readonly T[],
): Array<{ group: CommandPaletteGroup; items: T[] }> {
  const buckets = new Map<CommandPaletteGroup, T[]>();
  for (const group of COMMAND_PALETTE_GROUP_ORDER) {
    buckets.set(group, []);
  }
  for (const item of items) {
    const bucket = buckets.get(item.group);
    if (bucket) bucket.push(item);
  }
  const result: Array<{ group: CommandPaletteGroup; items: T[] }> = [];
  for (const group of COMMAND_PALETTE_GROUP_ORDER) {
    const list = buckets.get(group);
    if (list && list.length > 0) {
      result.push({ group, items: list });
    }
  }
  return result;
}
