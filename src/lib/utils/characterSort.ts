/**
 * Pure sorting helpers for saved characters and their variant lists.
 */

export type CharacterSortOrder =
  | "updated_desc"
  | "updated_asc"
  | "name_asc"
  | "name_desc";

export const CHARACTER_SORT_ORDERS: readonly CharacterSortOrder[] = [
  "updated_desc",
  "updated_asc",
  "name_asc",
  "name_desc",
];

export const DEFAULT_CHARACTER_SORT_ORDER: CharacterSortOrder = "updated_desc";

export interface SortableCharacter {
  name: string;
  createdAt: number;
  updatedAt: number;
}

const NAME_COLLATOR = new Intl.Collator(undefined, {
  sensitivity: "base",
  numeric: true,
});

/** Validate a stored sort key, falling back to the default when unknown. */
export function parseCharacterSortOrder(raw: unknown): CharacterSortOrder {
  if (
    typeof raw === "string" &&
    (CHARACTER_SORT_ORDERS as readonly string[]).includes(raw)
  ) {
    return raw as CharacterSortOrder;
  }
  return DEFAULT_CHARACTER_SORT_ORDER;
}

/** Compare two characters under the active sort order with deterministic tie-breakers. */
export function compareCharacters(
  a: SortableCharacter,
  b: SortableCharacter,
  sort: CharacterSortOrder,
): number {
  const byName = (x: SortableCharacter, y: SortableCharacter) =>
    NAME_COLLATOR.compare(x.name.trim(), y.name.trim());
  switch (sort) {
    case "name_asc":
      return byName(a, b) || b.updatedAt - a.updatedAt || a.createdAt - b.createdAt;
    case "name_desc":
      return byName(b, a) || b.updatedAt - a.updatedAt || a.createdAt - b.createdAt;
    case "updated_asc":
      return a.updatedAt - b.updatedAt || byName(a, b) || a.createdAt - b.createdAt;
    case "updated_desc":
    default:
      return b.updatedAt - a.updatedAt || byName(a, b) || a.createdAt - b.createdAt;
  }
}

/** Return a new array sorted under the active sort order without mutating `items`. */
export function sortCharacters<T extends SortableCharacter>(
  items: readonly T[],
  sort: CharacterSortOrder,
): T[] {
  return [...items].sort((a, b) => compareCharacters(a, b, sort));
}

/**
 * Sort variants belonging to a parent character. Alphabetical modes sort by name;
 * date modes keep the existing chronological creation order.
 */
export function sortCharacterVariants<T extends SortableCharacter>(
  variants: readonly T[],
  sort: CharacterSortOrder,
): T[] {
  const byName = (x: SortableCharacter, y: SortableCharacter) =>
    NAME_COLLATOR.compare(x.name.trim(), y.name.trim());
  return [...variants].sort((a, b) => {
    if (sort === "name_asc") return byName(a, b) || a.createdAt - b.createdAt;
    if (sort === "name_desc") return byName(b, a) || a.createdAt - b.createdAt;
    return a.createdAt - b.createdAt || byName(a, b);
  });
}
