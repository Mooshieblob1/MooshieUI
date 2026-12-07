import type { HfRepoFile } from "./api.js";

export type HfInputMode =
  | { kind: "empty" }
  | { kind: "repo"; repoInput: string }
  | { kind: "search"; query: string };

export interface HfTreeFolderNode {
  kind: "folder";
  name: string;
  path: string;
  children: HfTreeNode[];
  fileCount: number;
  totalBytes: number;
}

export interface HfTreeFileNode {
  kind: "file";
  name: string;
  path: string;
  file: HfRepoFile;
}

export type HfTreeNode = HfTreeFolderNode | HfTreeFileNode;

const RESERVED_HF_SEGMENTS = new Set([
  "api",
  "blog",
  "collections",
  "datasets",
  "docs",
  "enterprise",
  "join",
  "login",
  "models",
  "organizations",
  "papers",
  "pricing",
  "settings",
  "spaces",
  "tasks",
]);

function isRepoSegment(seg: string): boolean {
  return (
    seg.length > 0 &&
    seg.length <= 128 &&
    seg !== "." &&
    seg !== ".." &&
    !seg.includes("..") &&
    !seg.startsWith(".") &&
    !seg.endsWith(".") &&
    /^[A-Za-z0-9._-]+$/.test(seg)
  );
}

/**
 * Classify a Hugging Face browser input string as empty, a direct repo/URL
 * reference (`owner/repo` or `https://huggingface.co/...`), or a text search.
 */
export function parseHfInput(raw: string): HfInputMode {
  const trimmed = raw.trim();
  if (!trimmed) return { kind: "empty" };

  if (/^https?:\/\//i.test(trimmed)) {
    try {
      const parsed = new URL(trimmed);
      const host = parsed.hostname.toLowerCase();
      if (
        host === "huggingface.co" ||
        host === "www.huggingface.co" ||
        host === "hf.co" ||
        host === "www.hf.co"
      ) {
        return { kind: "repo", repoInput: trimmed };
      }
    } catch {
      // Fall through to search.
    }
    return { kind: "search", query: trimmed };
  }

  // `owner/repo` or `owner/repo/tree/main` shorthand without spaces.
  if (!/\s/.test(trimmed) && trimmed.includes("/")) {
    const clean = trimmed.replace(/^\/+|\/+$/g, "");
    const parts = clean.split("/").filter(Boolean);
    if (
      parts.length >= 2 &&
      !RESERVED_HF_SEGMENTS.has(parts[0].toLowerCase()) &&
      isRepoSegment(parts[0]) &&
      isRepoSegment(parts[1]) &&
      (parts.length === 2 || ["tree", "blob", "resolve"].includes(parts[2]))
    ) {
      return { kind: "repo", repoInput: clean };
    }
  }

  return { kind: "search", query: trimmed };
}

/** Extract `owner/repo` from a Hugging Face file or repository URL. */
export function extractHfRepoIdFromUrl(url: string): string | null {
  try {
    const parsed = new URL(url.trim());
    const host = parsed.hostname.toLowerCase();
    if (
      host !== "huggingface.co" &&
      host !== "www.huggingface.co" &&
      host !== "hf.co" &&
      host !== "www.hf.co"
    ) {
      return null;
    }
    const parts = parsed.pathname.split("/").filter(Boolean);
    if (parts.length < 2) return null;
    if (RESERVED_HF_SEGMENTS.has(parts[0].toLowerCase())) return null;
    if (!isRepoSegment(parts[0]) || !isRepoSegment(parts[1])) return null;
    return `${parts[0]}/${parts[1]}`;
  } catch {
    return null;
  }
}

/** Build a hierarchical folder tree (folders sorted before files) from flat HF repo files. */
export function buildHfFolderTree(files: readonly HfRepoFile[]): HfTreeNode[] {
  interface MutableFolder {
    name: string;
    path: string;
    folders: Map<string, MutableFolder>;
    files: HfTreeFileNode[];
  }

  const root: MutableFolder = {
    name: "",
    path: "",
    folders: new Map(),
    files: [],
  };

  for (const file of files) {
    const parts = file.path.split("/").filter(Boolean);
    if (parts.length === 0) continue;
    const fileName = parts[parts.length - 1];
    let cursor = root;
    for (let i = 0; i < parts.length - 1; i++) {
      const seg = parts[i];
      let next = cursor.folders.get(seg);
      if (!next) {
        const folderPath = cursor.path ? `${cursor.path}/${seg}` : seg;
        next = { name: seg, path: folderPath, folders: new Map(), files: [] };
        cursor.folders.set(seg, next);
      }
      cursor = next;
    }
    cursor.files.push({
      kind: "file",
      name: fileName,
      path: file.path,
      file,
    });
  }

  function finalize(folder: MutableFolder): HfTreeNode[] {
    const folderNodes: HfTreeFolderNode[] = [...folder.folders.values()]
      .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }))
      .map((sub) => {
        const children = finalize(sub);
        let fileCount = 0;
        let totalBytes = 0;
        for (const child of children) {
          if (child.kind === "file") {
            fileCount += 1;
            totalBytes += child.file.size;
          } else {
            fileCount += child.fileCount;
            totalBytes += child.totalBytes;
          }
        }
        return {
          kind: "folder",
          name: sub.name,
          path: sub.path,
          children,
          fileCount,
          totalBytes,
        };
      });

    const fileNodes = [...folder.files].sort((a, b) =>
      a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
    );
    return [...folderNodes, ...fileNodes];
  }

  return finalize(root);
}

/** Collect every folder path inside a built HF folder tree. */
export function collectTreeFolderPaths(nodes: readonly HfTreeNode[]): string[] {
  const paths: string[] = [];
  for (const node of nodes) {
    if (node.kind === "folder") {
      paths.push(node.path);
      paths.push(...collectTreeFolderPaths(node.children));
    }
  }
  return paths;
}

/** Sum the byte size of currently selected files. */
export function totalSelectedBytes(
  files: readonly HfRepoFile[],
  selectedPaths: ReadonlySet<string>,
): number {
  let total = 0;
  for (const f of files) {
    if (selectedPaths.has(f.path)) {
      total += f.size;
    }
  }
  return total;
}

/** Human-readable byte size formatting (SI / decimal-friendly binary thresholds). */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unitIdx = 0;
  while (value >= 1024 && unitIdx < units.length - 1) {
    value /= 1024;
    unitIdx += 1;
  }
  if (unitIdx === 0) return `${Math.round(value)} B`;
  return `${value >= 100 ? value.toFixed(0) : value >= 10 ? value.toFixed(1) : value.toFixed(2)} ${units[unitIdx]}`;
}
