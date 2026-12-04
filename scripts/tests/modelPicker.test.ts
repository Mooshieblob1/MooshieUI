import assert from "node:assert/strict";
import test from "node:test";

import { COMFY_PARTNER_IMAGE_MODELS } from "../../src/lib/utils/comfyImageModels.js";
import {
  countByTab,
  extractLocalFolders,
  filterModelEntries,
  formatPartnerEntryCost,
  groupEntriesBySource,
  matchesModelQuery,
  recordRecentKey,
  resolveQuickEntries,
  splitModelPath,
  togglePinnedKey,
  type ModelPickerEntry,
} from "../../src/lib/utils/modelPicker.js";

const SAMPLE_ENTRIES: ModelPickerEntry[] = [
  {
    key: "ckpt:anime\\illustrious_xl.safetensors",
    source: "local",
    kind: "checkpoint",
    label: "illustrious_xl.safetensors",
    folder: "anime",
    value: "anime\\illustrious_xl.safetensors",
    installed: true,
  },
  {
    key: "diff:flux/krea_2.safetensors",
    source: "local",
    kind: "diffusion",
    label: "krea_2.safetensors",
    folder: "flux",
    value: "flux/krea_2.safetensors",
    installed: true,
    isDiffusion: true,
  },
  {
    key: "rec:Anima Base v1.0",
    source: "download",
    kind: "recommended",
    label: "Anima Base v1.0",
    value: "Anima Base v1.0",
    installed: false,
    size: "4.2 GB",
    gateHint: "FP8",
  },
  {
    key: "comfy:comfy-partner:gpt-image-2.6",
    source: "comfy",
    kind: "comfy_partner",
    label: "GPT Image 2.6",
    value: "comfy-partner:gpt-image-2.6",
    installed: true,
    supportsEdit: true,
    costLabel: "~$0.04",
  },
  {
    key: "novelai:nai-diffusion-5-full",
    source: "novelai",
    kind: "novelai",
    label: "NovelAI V5 Full",
    value: "nai-diffusion-5-full",
    installed: true,
    adult: true,
  },
];

test("splitModelPath normalizes Windows and POSIX separators", () => {
  assert.deepEqual(splitModelPath("sdxl\\pony_v6.safetensors"), {
    name: "pony_v6.safetensors",
    folder: "sdxl",
  });
  assert.deepEqual(splitModelPath("sub/deep/model.safetensors"), {
    name: "model.safetensors",
    folder: "sub/deep",
  });
  assert.deepEqual(splitModelPath("flat.safetensors"), {
    name: "flat.safetensors",
  });
});

test("matchesModelQuery supports multi-token matching across label, folder, and gateHint", () => {
  assert.equal(matchesModelQuery(SAMPLE_ENTRIES[0], "anime illustrious"), true);
  assert.equal(matchesModelQuery(SAMPLE_ENTRIES[2], "anima fp8"), true);
  assert.equal(matchesModelQuery(SAMPLE_ENTRIES[2], "anima fp16"), false);
});

test("countByTab, filterModelEntries, groupEntriesBySource, and extractLocalFolders stay consistent", () => {
  assert.deepEqual(countByTab(SAMPLE_ENTRIES, ""), {
    all: 5,
    local: 2,
    download: 1,
    comfy: 1,
    novelai: 1,
  });
  assert.deepEqual(countByTab(SAMPLE_ENTRIES, "gpt"), {
    all: 1,
    local: 0,
    download: 0,
    comfy: 1,
    novelai: 0,
  });
  assert.deepEqual(extractLocalFolders(SAMPLE_ENTRIES), ["anime", "flux"]);
  assert.equal(filterModelEntries(SAMPLE_ENTRIES, "local", "", "flux").length, 1);

  const grouped = groupEntriesBySource(SAMPLE_ENTRIES);
  assert.deepEqual(
    grouped.map((g) => g.source),
    ["local", "novelai", "comfy", "download"],
  );
});

test("pinned and recent quick strip helpers deduplicate, cap, and prune stale entries", () => {
  const pins1 = togglePinnedKey([], "comfy:comfy-partner:gpt-image-2.6");
  const pins2 = togglePinnedKey(pins1, "novelai:nai-diffusion-5-full");
  assert.deepEqual(pins2, [
    "novelai:nai-diffusion-5-full",
    "comfy:comfy-partner:gpt-image-2.6",
  ]);
  assert.deepEqual(togglePinnedKey(pins2, "novelai:nai-diffusion-5-full"), [
    "comfy:comfy-partner:gpt-image-2.6",
  ]);

  let recents: string[] = [];
  for (const k of [
    "a",
    "b",
    "comfy:comfy-partner:gpt-image-2.6",
    "diff:flux/krea_2.safetensors",
    "missing:stale",
    "novelai:nai-diffusion-5-full",
  ]) {
    recents = recordRecentKey(recents, k, 4);
  }
  assert.equal(recents.length, 4);

  const quick = resolveQuickEntries(
    SAMPLE_ENTRIES,
    ["comfy:comfy-partner:gpt-image-2.6", "missing:pin"],
    recents,
    5,
  );
  assert.deepEqual(
    quick.pinned.map((e) => e.key),
    ["comfy:comfy-partner:gpt-image-2.6"],
  );
  assert.deepEqual(
    quick.recent.map((e) => e.key),
    ["novelai:nai-diffusion-5-full", "diff:flux/krea_2.safetensors"],
  );
});

test("formatPartnerEntryCost formats fixed estimates and GPU-second fallback", () => {
  const gpt = COMFY_PARTNER_IMAGE_MODELS.find((m) => m.id === "comfy-partner:gpt-image-2.6")!;
  const cloud = COMFY_PARTNER_IMAGE_MODELS.find((m) => m.id === "comfy-partner:cloud-flux-2")!;
  assert.equal(formatPartnerEntryCost(gpt, "GPU-s rate"), "~$0.04");
  assert.equal(formatPartnerEntryCost(cloud, "GPU-s rate"), "GPU-s rate");
});
