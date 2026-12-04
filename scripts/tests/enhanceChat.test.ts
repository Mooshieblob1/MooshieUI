import assert from "node:assert/strict";
import test from "node:test";
import {
  CHAT_CLAUSE,
  formatLivePromptForNai,
  hasLivePromptContent,
  joinReply,
  livePromptFingerprint,
  shouldAutoIncludeCurrent,
  splitReply,
} from "../../src/lib/utils/enhanceChat.ts";
import {
  emptySessions,
  hasAnyTurns,
  MAX_SESSION_TURNS,
  parseStoredTabSessions,
  pruneTabSessions,
  withChatSessionClause,
} from "../../src/lib/utils/enhancerSession.ts";
import { isEmptyPlaceholder, stripEmptyPlaceholder } from "../../src/lib/utils/emptyPlaceholder.ts";
import { h3LivePromptBlock } from "../../src/lib/utils/h3Prompt.ts";
import {
  normalizeNaiResponse,
  parseNaiEnvelope,
  parseNaiResponse,
} from "../../src/lib/utils/naiParse.ts";

test("a reply before the prompt is split off", () => {
  assert.deepEqual(splitReply("<reply>Made it rainy.</reply>\n1girl, rain, night"), {
    reply: "Made it rainy.",
    prompt: "1girl, rain, night",
  });
});

test("a reply alone has no prompt, and a bare prompt no reply", () => {
  assert.deepEqual(splitReply("<REPLY>Use fewer tags.</REPLY>"), { reply: "Use fewer tags.", prompt: "" });
  assert.deepEqual(splitReply("1girl, solo"), { reply: "", prompt: "1girl, solo" });
});

test("an unclosed reply runs to the first blank line", () => {
  assert.deepEqual(splitReply("<reply>Swapped the dress.\n\nBASE:\n1girl, red dress"), {
    reply: "Swapped the dress.",
    prompt: "BASE:\n1girl, red dress",
  });
  assert.deepEqual(splitReply("<reply>Just a thought"), { reply: "Just a thought", prompt: "" });
});

test("a reply after the prompt and a stray closing tag", () => {
  assert.deepEqual(splitReply("1girl, beach\n<reply>Added a beach.</reply>"), {
    reply: "Added a beach.",
    prompt: "1girl, beach",
  });
  assert.equal(splitReply("1girl</reply>").prompt, "1girl");
});

test("the stored shape splits back into the same parts", () => {
  for (const [reply, prompt] of [["Hi", "1girl"], ["", "1girl"], ["Hi", ""]]) {
    assert.deepEqual(splitReply(joinReply(reply, prompt)), { reply, prompt });
  }
});

test("the clause names the block the splitter reads", () => {
  assert.ok(CHAT_CLAUSE.includes("<reply>...</reply>"));
});

test("hasAnyTurns detects non-empty sessions across any flow", () => {
  const empty = emptySessions();
  assert.equal(hasAnyTurns(empty), false);
  const withNai = { ...empty, nai: [{ user: "u", assistant: "a", at: 1 }] };
  assert.equal(hasAnyTurns(withNai), true);
});

test("parseStoredTabSessions keeps valid non-empty tabs and caps turns", () => {
  const manyTurns = Array.from({ length: MAX_SESSION_TURNS + 5 }, (_, i) => ({
    user: `u${i}`,
    assistant: `a${i}`,
    at: i + 1,
  }));
  const raw = JSON.stringify({
    "tab-1": { nai: [{ user: "hi", assistant: "hello", at: 10 }, { bad: true }], enhance: [] },
    "tab-empty": { nai: [], enhance: [], h3: [], compose: [] },
    "": { nai: [{ user: "ignored", assistant: "ignored", at: 1 }] },
    "tab-capped": { enhance: manyTurns },
    "tab-bad": "not-an-object",
  });
  const parsed = parseStoredTabSessions(raw);
  assert.deepEqual(Object.keys(parsed).sort(), ["tab-1", "tab-capped"]);
  assert.deepEqual(parsed["tab-1"].nai, [{ user: "hi", assistant: "hello", at: 10 }]);
  assert.equal(parsed["tab-capped"].enhance.length, MAX_SESSION_TURNS);
  assert.equal(parsed["tab-capped"].enhance[0].at, 6);
  assert.deepEqual(parseStoredTabSessions("not json"), {});
  assert.deepEqual(parseStoredTabSessions(null), {});
});

test("pruneTabSessions keeps open parked non-empty tabs and drops closed or active tabs", () => {
  const turn = (at: number) => ({ user: `u${at}`, assistant: `a${at}`, at });
  const parked = {
    "tab-active": { ...emptySessions(), nai: [turn(1)] },
    "tab-parked": { ...emptySessions(), enhance: [turn(2)] },
    "tab-closed": { ...emptySessions(), h3: [turn(3)] },
    "tab-empty": emptySessions(),
  };
  const pruned = pruneTabSessions(parked, ["tab-active", "tab-parked", "tab-empty"], "tab-active");
  assert.deepEqual(Object.keys(pruned), ["tab-parked"]);
  assert.deepEqual(pruned["tab-parked"].enhance, [turn(2)]);
});

test("live prompt snapshot helpers detect content, fingerprint hand-edits, and omit empty fields", () => {
  const empty = { base: "  ", uc: "", characters: ["  "], characterUcs: [""] };
  assert.equal(hasLivePromptContent("nai", empty), false);
  assert.equal(hasLivePromptContent("general", { ...empty, uc: "lowres", characters: ["girl"] }), false);
  assert.equal(hasLivePromptContent("character", { ...empty, base: "girl" }), false);

  const naiSnap = { base: "1girl, cafe", uc: "", characters: ["girl, blue hair", "  "], characterUcs: ["", "red eyes"] };
  assert.equal(hasLivePromptContent("nai", naiSnap), true);
  const fpA = livePromptFingerprint("nai", naiSnap);
  assert.equal(shouldAutoIncludeCurrent(null, fpA), false);
  assert.equal(shouldAutoIncludeCurrent(fpA, fpA), false);
  assert.equal(shouldAutoIncludeCurrent(fpA, ""), false);
  assert.equal(
    shouldAutoIncludeCurrent(
      fpA,
      livePromptFingerprint("nai", { ...naiSnap, base: "1girl, rainy cafe" }),
    ),
    true,
  );

  const formatted = formatLivePromptForNai(naiSnap);
  assert.match(formatted, /BASE:\n1girl, cafe/);
  assert.match(formatted, /CHAR 1:\ngirl, blue hair/);
  assert.match(formatted, /CHAR 2 UC:\nred eyes/);
  assert.equal(formatted.includes("(empty)"), false);
  assert.equal(formatted.includes("UC:\n\n"), false);
});

test("withChatSessionClause distinguishes explicit edit vs loose revision and fresh start", () => {
  assert.equal(withChatSessionClause("SYS", 0, false, true), "SYS");
  const revision = withChatSessionClause("SYS", 2, false, true);
  assert.match(revision, /newest prompt answer as the working prompt/);
  assert.match(revision, /live prompt shown in context reflects their real boxes/);
  assert.match(revision, /clearly asks for a different, unrelated scene/);
  assert.equal(/[–—]/.test(revision), false);

  const explicit = withChatSessionClause("SYS", 2, true, false);
  assert.match(explicit, /authoritative and wins over your earlier answers/);
});

test("h3LivePromptBlock formats loose context and caps oversized text", () => {
  assert.equal(h3LivePromptBlock("   "), "");
  const block = h3LivePromptBlock("A knight sits by a campfire.");
  assert.match(block, /CURRENT VIDEO PROMPT BOX \(loose context only\):/);
  assert.match(block, /A knight sits by a campfire\./);
  assert.match(block, /girl standing up in a rainy street/);
  const capped = h3LivePromptBlock("x".repeat(5000));
  assert.equal(capped.includes("x".repeat(4001)), false);
  assert.ok(capped.length < 5000);
});

test("emptyPlaceholder catches common LLM placeholders while protecting real prompt tags", () => {
  for (const placeholder of [
    "",
    "   ",
    "(empty)",
    "(none)",
    "none",
    "N/A",
    "[empty]",
    "<none>",
    "{blank}",
    "—",
    "–",
    "-",
    "...",
    "null",
    "nothing",
    "none needed",
    "not applicable",
    "leave empty",
    "no custom uc",
    "no undesired content",
    "no negative prompt",
    "**(empty)**",
    '"N/A."',
  ]) {
    assert.equal(isEmptyPlaceholder(placeholder), true, `expected placeholder: ${placeholder}`);
    assert.equal(stripEmptyPlaceholder(placeholder), "");
  }

  for (const real of [
    "unchanged",
    "same",
    "keep",
    "no changes",
    "empty room",
    "blank stare",
    "no humans",
    "1girl, blue eyes",
  ]) {
    assert.equal(isEmptyPlaceholder(real), false, `expected real value: ${real}`);
    assert.equal(stripEmptyPlaceholder(real), real);
  }
});

test("parseNaiResponse and parseNaiEnvelope strip placeholders from base UC, character UCs, and optional fields", () => {
  const labelled = parseNaiResponse(
    `BASE:\n1girl, park\n\nUC:\n(empty)\n\nCHAR 1:\ngirl, blue hair\n\nCHAR 1 UC:\nno custom UC\n\nCHAR 2:\n[none]\n\nNOTE:\nN/A`,
  );
  assert.equal(labelled.base, "1girl, park");
  assert.equal(labelled.uc, "");
  assert.deepEqual(labelled.characters, ["girl, blue hair"]);
  assert.deepEqual(labelled.characterUcs, [""]);
  assert.equal(labelled.note, "");

  const emptyBase = parseNaiResponse("BASE:\n(empty)\n\nUC:\n—");
  assert.equal(emptyBase.base, "");
  assert.equal(emptyBase.uc, "");

  const keptUnchanged = parseNaiResponse("BASE:\n1girl\n\nUC:\nlowres\n\nCHAR 1:\nunchanged");
  assert.deepEqual(keptUnchanged.characters, ["unchanged"]);

  const jsonEnv = parseNaiEnvelope(
    JSON.stringify({
      base_tags: "1girl, cafe",
      base_prose: "She reads by the window.",
      text: "N/A",
      uc: "(empty)",
      characters: [
        { prompt: "girl, glasses", uc: "none needed" },
        { prompt: "(empty)", uc: "" },
      ],
      note: "none",
      canon: ["(none)", "Canon hair is longer"],
      memory: ["—"],
      reply: "Updated.",
    }),
    true,
  );
  assert.equal(jsonEnv.parsed.base, "1girl, cafe\n\nShe reads by the window.");
  assert.equal(jsonEnv.parsed.uc, "");
  assert.deepEqual(jsonEnv.parsed.characters, ["girl, glasses"]);
  assert.deepEqual(jsonEnv.parsed.characterUcs, [""]);
  assert.equal(jsonEnv.parsed.note, "");
  assert.deepEqual(jsonEnv.parsed.canon, ["Canon hair is longer"]);
  assert.deepEqual(jsonEnv.parsed.memory, []);
});

test("parseNaiResponse and normalizeNaiResponse handle Gemini markdown headings, bold labels, thought blocks, and Text headers", () => {
  const boldColonInside = parseNaiResponse(
    `**BASE:** 1girl, solo, cafe\n\nShe sips coffee.\n\n**UC:**\n\n**CHAR 1:** girl, red hair\n\n**CHAR 1 UC:** blue jacket\n\n**NOTE:** None`,
  );
  assert.equal(boldColonInside.base, "1girl, solo, cafe\n\nShe sips coffee.");
  assert.equal(boldColonInside.uc, "");
  assert.deepEqual(boldColonInside.characters, ["girl, red hair"]);
  assert.deepEqual(boldColonInside.characterUcs, ["blue jacket"]);
  assert.equal(boldColonInside.note, "");

  const markdownHeadings = parseNaiResponse(
    `### BASE\n1girl, park\n\n### UC\n\n### CHAR 1:\ngirl, blue eyes\n\n## CHAR 2\nboy, green eyes`,
  );
  assert.equal(markdownHeadings.base, "1girl, park");
  assert.equal(markdownHeadings.uc, "");
  assert.deepEqual(markdownHeadings.characters, ["girl, blue eyes", "boy, green eyes"]);

  const standaloneBold = parseNaiResponse(
    `**BASE**\n1girl, sunlit room\n\n**UC**\n(empty)`,
  );
  assert.equal(standaloneBold.base, "1girl, sunlit room");
  assert.equal(standaloneBold.uc, "");

  const ordinaryProse = parseNaiResponse(
    `<thought>internal chain</thought>\nBase of the cliff, sunset\nNote in her hand\nMemory lane, warm light`,
  );
  assert.equal(ordinaryProse.base, "Base of the cliff, sunset\nNote in her hand\nMemory lane, warm light");
  assert.equal(ordinaryProse.note, "");
  assert.deepEqual(ordinaryProse.memory, []);

  const textSubheadings = normalizeNaiResponse(
    parseNaiResponse(
      `BASE:\n1girl, cafe, speech bubble, english text\n\nShe waves.\n\n**Text:**\nWAIT UP\n\nUC:\n\n### Text: Hello`,
    ),
  );
  assert.equal(textSubheadings.base, "1girl, cafe, speech bubble, english text\n\nShe waves.\n\nText:\nWAIT UP");
  assert.equal(textSubheadings.uc, "Text: Hello");
});
