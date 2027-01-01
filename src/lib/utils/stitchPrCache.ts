/**
 * User-scoped IndexedDB LRU cache (max 24 entries) for combined multi-character
 * Stitch PR images so identical character+position stitches reuse the previous
 * combined result immediately without regenerating or re-stitching.
 */
import { userScopedKey } from "./ipc.js";

export const STITCH_PR_CACHE_MAX = 24;

export interface CachedStitchEntry {
  key: string;
  image: string;
  width: number;
  height: number;
  characterIds: (string | null)[];
  labels: string[];
  updatedAt: number;
}

const DB_PREFIX = "mooshieui.stitchPrCache";
const STORE_NAME = "entries";

function dbName(): string {
  return userScopedKey(DB_PREFIX);
}

function openCacheDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    if (typeof indexedDB === "undefined") {
      reject(new Error("IndexedDB unavailable"));
      return;
    }
    const req = indexedDB.open(dbName(), 1);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME, { keyPath: "key" });
      }
    };
    req.onsuccess = () => {
      req.result.onversionchange = () => req.result.close();
      resolve(req.result);
    };
    req.onerror = () => reject(req.error);
  });
}

function sanitizeCachedEntry(raw: unknown): CachedStitchEntry | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  if (typeof r.key !== "string" || !r.key || typeof r.image !== "string" || !r.image) {
    return null;
  }
  const width = typeof r.width === "number" && Number.isFinite(r.width) ? r.width : 0;
  const height = typeof r.height === "number" && Number.isFinite(r.height) ? r.height : 0;
  const updatedAt = typeof r.updatedAt === "number" && Number.isFinite(r.updatedAt) ? r.updatedAt : 0;
  const characterIds = Array.isArray(r.characterIds)
    ? r.characterIds.map((x) => (typeof x === "string" ? x : null))
    : [];
  const labels = Array.isArray(r.labels)
    ? r.labels.filter((x): x is string => typeof x === "string")
    : [];
  return {
    key: r.key,
    image: r.image,
    width,
    height,
    characterIds,
    labels,
    updatedAt,
  };
}

/** Load up to `STITCH_PR_CACHE_MAX` most-recent entries from IndexedDB. */
export async function loadStitchPrCache(): Promise<CachedStitchEntry[]> {
  if (typeof indexedDB === "undefined") return [];
  let db: IDBDatabase | null = null;
  try {
    db = await openCacheDb();
    const rows = await new Promise<unknown[]>((resolve, reject) => {
      const tx = db!.transaction([STORE_NAME], "readonly");
      const req = tx.objectStore(STORE_NAME).getAll();
      tx.oncomplete = () => resolve(Array.isArray(req.result) ? req.result : []);
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error ?? new Error("aborted"));
    });
    const parsed = rows
      .map(sanitizeCachedEntry)
      .filter((e): e is CachedStitchEntry => e !== null)
      .sort((a, b) => b.updatedAt - a.updatedAt);
    return parsed.slice(0, STITCH_PR_CACHE_MAX);
  } catch {
    return [];
  } finally {
    db?.close();
  }
}

/** Persist one entry and prune older entries beyond `STITCH_PR_CACHE_MAX`. Best-effort. */
export async function saveStitchPrCacheEntry(entry: CachedStitchEntry): Promise<void> {
  if (typeof indexedDB === "undefined") return;
  let db: IDBDatabase | null = null;
  try {
    db = await openCacheDb();
    await new Promise<void>((resolve, reject) => {
      const tx = db!.transaction([STORE_NAME], "readwrite");
      const store = tx.objectStore(STORE_NAME);
      const plainEntry: CachedStitchEntry = {
        key: entry.key,
        image: entry.image,
        width: entry.width,
        height: entry.height,
        characterIds: [...entry.characterIds],
        labels: [...entry.labels],
        updatedAt: entry.updatedAt,
      };
      store.put(plainEntry);
      const allReq = store.getAll();
      allReq.onsuccess = () => {
        const list = (Array.isArray(allReq.result) ? allReq.result : [])
          .map(sanitizeCachedEntry)
          .filter((e): e is CachedStitchEntry => e !== null)
          .sort((a, b) => b.updatedAt - a.updatedAt);
        for (const stale of list.slice(STITCH_PR_CACHE_MAX)) {
          store.delete(stale.key);
        }
      };
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error ?? new Error("aborted"));
    });
  } catch {
    /* Quota / private browsing: in-memory mirror still holds session hits */
  } finally {
    db?.close();
  }
}

/** Delete one cached entry by key (for explicit Restitch replacement). Best-effort. */
export async function deleteStitchPrCacheEntry(key: string): Promise<void> {
  if (typeof indexedDB === "undefined" || !key) return;
  let db: IDBDatabase | null = null;
  try {
    db = await openCacheDb();
    await new Promise<void>((resolve, reject) => {
      const tx = db!.transaction([STORE_NAME], "readwrite");
      tx.objectStore(STORE_NAME).delete(key);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error ?? new Error("aborted"));
    });
  } catch {
    /* ignore */
  } finally {
    db?.close();
  }
}
