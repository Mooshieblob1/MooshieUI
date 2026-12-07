import assert from "node:assert/strict";
import test from "node:test";

import type { HfRepoFile } from "../../src/lib/utils/api.js";
import {
  buildHfFolderTree,
  collectTreeFolderPaths,
  extractHfRepoIdFromUrl,
  formatBytes,
  parseHfInput,
  totalSelectedBytes,
} from "../../src/lib/utils/huggingface.js";

function makeFile(path: string, size: number, category = "diffusion_models"): HfRepoFile {
  const filename = path.split("/").pop() ?? path;
  return {
    path,
    filename,
    suggested_filename: filename,
    size,
    sha256: null,
    is_model_file: true,
    suggested_category: category,
    download_url: `https://huggingface.co/owner/repo/resolve/main/${path}`,
    already_installed: false,
    installed_path: null,
  };
}

test("parseHfInput distinguishes empty, repo/URL, and search queries", () => {
  assert.deepEqual(parseHfInput("   "), { kind: "empty" });
  assert.deepEqual(parseHfInput("black-forest-labs/FLUX.1-dev"), {
    kind: "repo",
    repoInput: "black-forest-labs/FLUX.1-dev",
  });
  assert.deepEqual(parseHfInput("https://huggingface.co/Comfy-Org/Z-Image-Turbo/tree/main"), {
    kind: "repo",
    repoInput: "https://huggingface.co/Comfy-Org/Z-Image-Turbo/tree/main",
  });
  assert.deepEqual(parseHfInput("https://hf.co/Acly/Omni-SR"), {
    kind: "repo",
    repoInput: "https://hf.co/Acly/Omni-SR",
  });
  assert.deepEqual(parseHfInput("flux gguf"), {
    kind: "search",
    query: "flux gguf",
  });
  assert.deepEqual(parseHfInput("https://example.com/owner/repo"), {
    kind: "search",
    query: "https://example.com/owner/repo",
  });
  assert.deepEqual(parseHfInput("datasets/foo/bar"), {
    kind: "search",
    query: "datasets/foo/bar",
  });
});

test("extractHfRepoIdFromUrl extracts owner/repo and rejects invalid URLs", () => {
  assert.equal(
    extractHfRepoIdFromUrl(
      "https://huggingface.co/Comfy-Org/flux2-klein-9B/resolve/main/split_files/text_encoders/qwen_3_8b_fp8mixed.safetensors",
    ),
    "Comfy-Org/flux2-klein-9B",
  );
  assert.equal(extractHfRepoIdFromUrl("https://hf.co/Acly/Omni-SR/tree/main"), "Acly/Omni-SR");
  assert.equal(extractHfRepoIdFromUrl("https://huggingface.co/datasets/foo/bar"), null);
  assert.equal(extractHfRepoIdFromUrl("https://civitai.com/models/123"), null);
});

test("buildHfFolderTree nests folders cleanly and sums sizes and counts", () => {
  const files = [
    makeFile("README.md", 100),
    makeFile("split_files/vae/ae.safetensors", 335_000_000, "vae"),
    makeFile("split_files/diffusion_models/model.safetensors", 6_000_000_000, "diffusion_models"),
    makeFile("ae_root.safetensors", 1000, "vae"),
  ];

  const tree = buildHfFolderTree(files);
  assert.equal(tree[0].kind, "folder");
  if (tree[0].kind !== "folder") throw new Error("expected folder");
  assert.equal(tree[0].name, "split_files");
  assert.equal(tree[0].fileCount, 2);
  assert.equal(tree[0].totalBytes, 6_335_000_000);
  assert.deepEqual(collectTreeFolderPaths(tree), [
    "split_files",
    "split_files/diffusion_models",
    "split_files/vae",
  ]);

  assert.equal(tree[1].kind, "file");
  assert.equal(tree[2].kind, "file");
});

test("totalSelectedBytes and formatBytes calculate totals accurately", () => {
  const files = [makeFile("a.safetensors", 1024), makeFile("b.safetensors", 2048)];
  assert.equal(totalSelectedBytes(files, new Set(["b.safetensors"])), 2048);
  assert.equal(totalSelectedBytes(files, new Set(["a.safetensors", "b.safetensors"])), 3072);
  assert.equal(formatBytes(0), "0 B");
  assert.equal(formatBytes(1024), "1.00 KB");
  assert.equal(formatBytes(1024 * 1024 * 512), "512 MB");
});
