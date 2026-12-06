import type { ArchitectureSpec } from "./architectures.js";

export const DISMISSED_MISPLACED_MODELS_KEY = "mooshieui.dismissed_misplaced_models.v1";

/**
 * Legacy split-only model families that ship diffusion weights without a baked
 * text encoder and must live in `models/diffusion_models/` unless explicitly
 * packaged as an all-in-one checkpoint.
 */
export const LEGACY_SPLIT_ONLY_FAMILIES: ReadonlySet<string> = new Set([
  "anima",
  "zit",
  "zib",
  "flux",
  "flux1d",
  "flux1s",
  "flux1krea",
  "flux1kontext",
  "flux2d",
  "flux3klein",
  "flux3kleinbase",
  "qwen",
  "qwen_edit",
  "qwen_edit_plus",
  "krea2",
  "ideogram4",
  "chroma",
]);

const ALL_IN_ONE_FILENAME_RE = /(?:^|[^a-z0-9])(aio|all[_-]?in[_-]?one)(?:[^a-z0-9]|$)/i;

/** True when a filename clearly identifies an all-in-one single-file checkpoint. */
export function isAllInOneCheckpointFilename(filename: string): boolean {
  const base = (filename.split(/[\\/]/).pop() ?? filename).trim();
  if (!base) return false;
  return ALL_IN_ONE_FILENAME_RE.test(base);
}

/**
 * Returns `true` when the currently selected checkpoint is a split-only model
 * sitting in `models/checkpoints/` (loaded with `useSplitModel === false`),
 * excluding filenames clearly marked as all-in-one checkpoints.
 */
export function isSplitOnlyModelInCheckpoints(
  checkpoint: string,
  useSplitModel: boolean,
  modelFamily: string | null | undefined,
  architectures: readonly ArchitectureSpec[],
): boolean {
  if (useSplitModel) return false;
  const trimmed = checkpoint.trim();
  if (!trimmed) return false;
  const family = (modelFamily ?? "").trim();
  if (!family || family === "unknown") return false;
  if (isAllInOneCheckpointFilename(trimmed)) return false;

  for (const arch of architectures) {
    if (arch.families.some((f) => f.family === family)) {
      return arch.split_only === true;
    }
  }

  return LEGACY_SPLIT_ONLY_FAMILIES.has(family);
}

function defaultStorage(): Storage | null {
  return typeof localStorage !== "undefined" ? localStorage : null;
}

/** Read the set of misplaced-model filenames dismissed by the user. */
export function loadDismissedMisplacedModels(
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): Set<string> {
  if (!storage) return new Set();
  try {
    const raw = storage.getItem(DISMISSED_MISPLACED_MODELS_KEY);
    if (!raw) return new Set();
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    return new Set(
      parsed.filter((v): v is string => typeof v === "string" && v.trim() !== "").map((v) => v.trim()),
    );
  } catch {
    return new Set();
  }
}

/** True when the misplaced-model alert for `checkpoint` was dismissed. */
export function isMisplacedModelDismissed(
  checkpoint: string,
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): boolean {
  const trimmed = checkpoint.trim();
  if (!trimmed) return false;
  return loadDismissedMisplacedModels(storage).has(trimmed);
}

/** Persist dismissal for `checkpoint` and return the updated dismissed set. */
export function dismissMisplacedModel(
  checkpoint: string,
  storage: Pick<Storage, "getItem" | "setItem"> | null = defaultStorage(),
): Set<string> {
  const next = loadDismissedMisplacedModels(storage);
  const trimmed = checkpoint.trim();
  if (trimmed) {
    next.add(trimmed);
    if (storage) {
      try {
        storage.setItem(DISMISSED_MISPLACED_MODELS_KEY, JSON.stringify([...next]));
      } catch {
        // Ignore storage quota or private-mode errors.
      }
    }
  }
  return next;
}
