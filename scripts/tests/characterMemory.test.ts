import assert from "node:assert/strict";
import test from "node:test";
import {
  DEFAULT_MEMORY_BUDGET,
  LOCAL_LARGE_MEMORY_BUDGET,
  LOCAL_SMALL_MEMORY_BUDGET,
  buildPendingLearnedFacts,
  memoryBudgetFor,
  memoryForRequest,
  type CharacterMemoryFile,
} from "../../src/lib/utils/characterMemory.ts";

function file(id: string, name: string, content: string): CharacterMemoryFile {
  return { id, name, content, updatedAt: 1 };
}

test("memoryBudgetFor picks tighter limits for smaller bundled local models", () => {
  assert.deepEqual(memoryBudgetFor(true, "qwen3-4b-instruct"), DEFAULT_MEMORY_BUDGET);
  assert.deepEqual(memoryBudgetFor(false, "qwen3-4b-instruct"), LOCAL_SMALL_MEMORY_BUDGET);
  assert.deepEqual(memoryBudgetFor(false, "qwen25-7b-instruct"), LOCAL_SMALL_MEMORY_BUDGET);
  assert.deepEqual(memoryBudgetFor(false, "qwen38-27b"), LOCAL_LARGE_MEMORY_BUDGET);
  assert.ok(LOCAL_SMALL_MEMORY_BUDGET.total < LOCAL_LARGE_MEMORY_BUDGET.total);
  assert.ok(LOCAL_LARGE_MEMORY_BUDGET.total < DEFAULT_MEMORY_BUDGET.total);
});

test("memoryForRequest trims character notes to the supplied budget", () => {
  const longNote = "a".repeat(5000);
  const cards = [
    { id: "1", ownerId: "1", name: "Alice", prompt: "1girl", memory: [file("f1", "notes.md", longNote)] },
    { id: "2", ownerId: "2", name: "Bob", prompt: "1boy", memory: [file("f2", "notes.md", longNote)] },
    { id: "3", ownerId: "3", name: "Carol", prompt: "1girl", memory: [file("f3", "notes.md", longNote)] },
  ];
  const picks = memoryForRequest(cards, ["Alice, Bob, Carol"], "", LOCAL_SMALL_MEMORY_BUDGET);
  assert.equal(picks.length, LOCAL_SMALL_MEMORY_BUDGET.maxCharacters);
  assert.ok(picks.every((p) => p.notes.length <= LOCAL_SMALL_MEMORY_BUDGET.perCharacter + 40));
  const totalLen = picks.reduce((sum, p) => sum + p.notes.length, 0);
  assert.ok(totalLen <= LOCAL_SMALL_MEMORY_BUDGET.total + 80);
});

test("buildPendingLearnedFacts filters duplicates and matches owners for review", () => {
  const alice = {
    id: "alice",
    name: "Alice (casual)",
    memory: [file("f1", "personality.md", "- Cheerful and energetic")],
  };
  const owner = { ...alice };
  const learned = [
    { name: "Alice", file: "personality.md", fact: "Cheerful and energetic" },
    { name: "Alice", file: "outfits.md", fact: "Wears a red scarf in winter" },
    { name: "Alice", file: "outfits.md", fact: "Wears a red scarf in winter" },
    { name: "Unknown", file: "notes.md", fact: "Should be ignored" },
  ];
  const pending = buildPendingLearnedFacts(learned, [alice], () => owner);
  assert.equal(pending.length, 1);
  assert.equal(pending[0].ownerId, "alice");
  assert.equal(pending[0].file, "outfits.md");
  assert.equal(pending[0].fact, "Wears a red scarf in winter");
  assert.equal(pending[0].keep, true);
});

test("memoryForRequest requires whole-word boundaries and strips prompt comments", () => {
  const cards = [
    { id: "rin", ownerId: "rin", name: "Rin", prompt: "1girl, black hair", memory: [file("f1", "notes.md", "Loves ramen")] },
    { id: "ai", ownerId: "ai", name: "Ai", prompt: "1girl, idol", memory: [file("f2", "notes.md", "Sings on stage")] },
    { id: "leo", ownerId: "leo", name: "Leo", prompt: "1boy, blonde", memory: [file("f3", "notes.md", "Carries a shield")] },
    { id: "rem", ownerId: "rem", name: "Rem", prompt: "1girl, blue hair", memory: [file("f4", "notes.md", "Maid uniform")] },
    { id: "ana", ownerId: "ana", name: "Ana", prompt: "1girl, scarf", memory: [file("f5", "notes.md", "Quiet archer")] },
    { id: "sakura", ownerId: "sakura", name: "桜", prompt: "1girl, pink kimono", memory: [file("f6", "notes.md", "Fox ears")] },
    { id: "alice", ownerId: "alice", name: "Alice", prompt: "1girl, mage hat", memory: [file("f7", "notes.md", "Casts ice spells")] },
    { id: "bob", ownerId: "bob", name: "Bob", prompt: "1boy, jacket", memory: [file("f8", "notes.md", "Wears goggles")] },
  ];

  assert.deepEqual(
    memoryForRequest(cards, ["1girl, wearing earrings in spring, long hair in the rain, leotard, remove hat, holding a katana, // Alice"]),
    [],
  );

  const realHits = memoryForRequest(cards, ["Rin sitting at a cafe, 桜が笑っている, Alice, Bob"]);
  assert.deepEqual(
    realHits.map((c) => c.id),
    ["rin", "sakura", "alice", "bob"],
  );
});
