import assert from "node:assert/strict";
import test from "node:test";
import {
  CHARACTER_SORT_ORDERS,
  DEFAULT_CHARACTER_SORT_ORDER,
  parseCharacterSortOrder,
  sortCharacters,
  sortCharacterVariants,
  type SortableCharacter,
} from "../../src/lib/utils/characterSort.ts";

function char(
  name: string,
  updatedAt: number,
  createdAt = updatedAt,
): SortableCharacter & { id: string } {
  return { id: `${name}-${createdAt}-${updatedAt}`, name, createdAt, updatedAt };
}

test("parseCharacterSortOrder validates known orders and falls back to default", () => {
  for (const order of CHARACTER_SORT_ORDERS) {
    assert.equal(parseCharacterSortOrder(order), order);
  }
  assert.equal(parseCharacterSortOrder(null), DEFAULT_CHARACTER_SORT_ORDER);
  assert.equal(parseCharacterSortOrder(undefined), DEFAULT_CHARACTER_SORT_ORDER);
  assert.equal(parseCharacterSortOrder(""), DEFAULT_CHARACTER_SORT_ORDER);
  assert.equal(parseCharacterSortOrder("random"), DEFAULT_CHARACTER_SORT_ORDER);
  assert.equal(parseCharacterSortOrder(123), DEFAULT_CHARACTER_SORT_ORDER);
});

test("sortCharacters sorts alphabetically case-insensitively and naturally without mutating input", () => {
  const input = [
    char("charlie", 300),
    char("  Alice 10", 100),
    char("Bob", 400),
    char("alice 2", 200),
  ];
  const snapshot = input.map((c) => c.id);

  assert.deepEqual(
    sortCharacters(input, "name_asc").map((c) => c.name),
    ["alice 2", "  Alice 10", "Bob", "charlie"],
  );
  assert.deepEqual(
    sortCharacters(input, "name_desc").map((c) => c.name),
    ["charlie", "Bob", "  Alice 10", "alice 2"],
  );
  assert.deepEqual(
    input.map((c) => c.id),
    snapshot,
  );
});

test("sortCharacters supports date sorts and deterministic tie-breaking", () => {
  const input = [
    char("Zelda", 200, 10),
    char("Alpha", 200, 20),
    char("Same", 100, 30),
    char("Same", 300, 40),
  ];

  // Equal updatedAt falls back to name A-Z; equal name falls back to updatedAt desc.
  assert.deepEqual(
    sortCharacters(input, "updated_desc").map((c) => `${c.name}:${c.updatedAt}`),
    ["Same:300", "Alpha:200", "Zelda:200", "Same:100"],
  );
  assert.deepEqual(
    sortCharacters(input, "updated_asc").map((c) => `${c.name}:${c.updatedAt}`),
    ["Same:100", "Alpha:200", "Zelda:200", "Same:300"],
  );
  assert.deepEqual(
    sortCharacters(input, "name_asc").map((c) => `${c.name}:${c.updatedAt}`),
    ["Alpha:200", "Same:300", "Same:100", "Zelda:200"],
  );
  assert.deepEqual(
    sortCharacters(input, "name_desc").map((c) => `${c.name}:${c.updatedAt}`),
    ["Zelda:200", "Same:300", "Same:100", "Alpha:200"],
  );
});

test("sortCharacterVariants sorts alphabetically in name modes and chronologically in date modes", () => {
  const variants = [
    char("Summer", 500, 20),
    char("Winter", 100, 10),
    char("Casual", 300, 30),
  ];

  assert.deepEqual(
    sortCharacterVariants(variants, "name_asc").map((v) => v.name),
    ["Casual", "Summer", "Winter"],
  );
  assert.deepEqual(
    sortCharacterVariants(variants, "name_desc").map((v) => v.name),
    ["Winter", "Summer", "Casual"],
  );
  assert.deepEqual(
    sortCharacterVariants(variants, "updated_desc").map((v) => v.name),
    ["Winter", "Summer", "Casual"],
  );
  assert.deepEqual(
    sortCharacterVariants(variants, "updated_asc").map((v) => v.name),
    ["Winter", "Summer", "Casual"],
  );
});
