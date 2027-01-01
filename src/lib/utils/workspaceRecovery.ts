/**
 * Per-user IndexedDB persistence for unsaved ImageEditor and CanvasEditor sessions.
 */

import { getAuthUser, isBrowserMode } from "./ipc.js";
import {
  exceedsRecoveryBudget,
  hasRecoverableCanvasContent,
  isRecoveryFresh,
  sanitizeCanvasRecoveryMeta,
  sanitizeEditorRecoveryMeta,
  type CanvasRecoveryMeta,
  type CanvasRecoverySummary,
  type EditorRecoveryMeta,
  type EditorRecoverySummary,
} from "./workspaceRecoveryLogic.js";

export * from "./workspaceRecoveryLogic.js";

const EDITOR_STORE = "editor";
const CANVAS_STORE = "canvas";
const CURRENT_KEY = "current";

export interface EditorRecoveryRecord {
  meta: EditorRecoveryMeta;
  layerBlobs: Blob[];
  maskBlobs: (Blob | null)[];
  novelAiBytes?: Uint8Array | null;
}

export interface CanvasRecoveryRecord {
  meta: CanvasRecoveryMeta;
  layerBlobs: (Blob | null)[];
  referenceBlob: Blob | null;
}

export function recoveryOwner(): string {
  return isBrowserMode ? (getAuthUser() ?? "local") : "local";
}

function openRecoveryDb(owner: string): Promise<IDBDatabase | null> {
  if (typeof indexedDB === "undefined") return Promise.resolve(null);
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(`mooshieui.workspace.recovery.${owner}`, 1);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(EDITOR_STORE)) {
        db.createObjectStore(EDITOR_STORE);
      }
      if (!db.objectStoreNames.contains(CANVAS_STORE)) {
        db.createObjectStore(CANVAS_STORE);
      }
    };
    request.onsuccess = () => {
      request.result.onversionchange = () => request.result.close();
      resolve(request.result);
    };
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error("Workspace recovery database is open in another window"));
  });
}

async function runTx<T>(
  owner: string,
  storeName: string,
  mode: IDBTransactionMode,
  run: (store: IDBObjectStore) => () => T,
): Promise<T | null> {
  let db: IDBDatabase | null = null;
  try {
    db = await openRecoveryDb(owner);
  } catch {
    return null;
  }
  if (!db) return null;
  try {
    return await new Promise<T>((resolve, reject) => {
      const tx = db!.transaction([storeName], mode);
      const result = run(tx.objectStore(storeName));
      tx.oncomplete = () => resolve(result());
      tx.onabort = () => reject(tx.error ?? new Error("Recovery transaction aborted"));
      tx.onerror = () => reject(tx.error);
    });
  } catch {
    return null;
  } finally {
    db.close();
  }
}

const plain = <T>(value: T): T => JSON.parse(JSON.stringify(value));

export async function saveEditorRecovery(record: EditorRecoveryRecord): Promise<boolean> {
  const sanitized = sanitizeEditorRecoveryMeta(plain(record.meta));
  if (!sanitized) return false;
  if (
    record.layerBlobs.length !== sanitized.layers.length ||
    record.maskBlobs.length !== sanitized.layers.length ||
    record.layerBlobs.some((b) => !(b instanceof Blob) || b.size <= 0)
  ) {
    return false;
  }
  if (exceedsRecoveryBudget([...record.layerBlobs, ...record.maskBlobs])) {
    return false;
  }
  const payload: EditorRecoveryRecord = {
    meta: sanitized,
    layerBlobs: [...record.layerBlobs],
    maskBlobs: [...record.maskBlobs],
    novelAiBytes: record.novelAiBytes ? new Uint8Array(record.novelAiBytes) : null,
  };
  const ok = await runTx(recoveryOwner(), EDITOR_STORE, "readwrite", (store) => {
    store.put(payload, CURRENT_KEY);
    return () => true;
  });
  return ok === true;
}

export async function clearEditorRecovery(): Promise<void> {
  await runTx(recoveryOwner(), EDITOR_STORE, "readwrite", (store) => {
    store.delete(CURRENT_KEY);
    return () => undefined;
  });
}

export async function loadEditorRecovery(): Promise<EditorRecoveryRecord | null> {
  const raw = await runTx<unknown>(recoveryOwner(), EDITOR_STORE, "readonly", (store) => {
    const req = store.get(CURRENT_KEY);
    return () => req.result;
  });
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Partial<EditorRecoveryRecord>;
  const meta = sanitizeEditorRecoveryMeta(obj.meta);
  if (
    !meta ||
    !isRecoveryFresh(meta.savedAt) ||
    !Array.isArray(obj.layerBlobs) ||
    !Array.isArray(obj.maskBlobs) ||
    obj.layerBlobs.length !== meta.layers.length ||
    obj.maskBlobs.length !== meta.layers.length ||
    obj.layerBlobs.some((b) => !(b instanceof Blob) || b.size <= 0)
  ) {
    await clearEditorRecovery();
    return null;
  }
  return {
    meta,
    layerBlobs: obj.layerBlobs,
    maskBlobs: obj.maskBlobs,
    novelAiBytes: obj.novelAiBytes instanceof Uint8Array ? obj.novelAiBytes : null,
  };
}

export async function peekEditorRecoverySummary(): Promise<EditorRecoverySummary | null> {
  const record = await loadEditorRecovery();
  if (!record) return null;
  return {
    savedAt: record.meta.savedAt,
    name: record.meta.name,
    docW: record.meta.docW,
    docH: record.meta.docH,
    layerCount: record.meta.layers.length,
  };
}

export async function saveCanvasRecovery(record: CanvasRecoveryRecord): Promise<boolean> {
  const sanitized = sanitizeCanvasRecoveryMeta(plain(record.meta));
  if (!sanitized) return false;
  if (record.layerBlobs.length !== sanitized.layers.length) return false;
  const sizes = record.layerBlobs.map((b) => (b instanceof Blob ? b.size : 0));
  if (!hasRecoverableCanvasContent(sanitized, sizes)) return false;
  if (exceedsRecoveryBudget([...record.layerBlobs, record.referenceBlob])) {
    return false;
  }
  const payload: CanvasRecoveryRecord = {
    meta: sanitized,
    layerBlobs: [...record.layerBlobs],
    referenceBlob: record.referenceBlob ?? null,
  };
  const ok = await runTx(recoveryOwner(), CANVAS_STORE, "readwrite", (store) => {
    store.put(payload, CURRENT_KEY);
    return () => true;
  });
  return ok === true;
}

export async function clearCanvasRecovery(): Promise<void> {
  await runTx(recoveryOwner(), CANVAS_STORE, "readwrite", (store) => {
    store.delete(CURRENT_KEY);
    return () => undefined;
  });
}

export async function loadCanvasRecovery(): Promise<CanvasRecoveryRecord | null> {
  const raw = await runTx<unknown>(recoveryOwner(), CANVAS_STORE, "readonly", (store) => {
    const req = store.get(CURRENT_KEY);
    return () => req.result;
  });
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Partial<CanvasRecoveryRecord>;
  const meta = sanitizeCanvasRecoveryMeta(obj.meta);
  if (
    !meta ||
    !isRecoveryFresh(meta.savedAt) ||
    !Array.isArray(obj.layerBlobs) ||
    obj.layerBlobs.length !== meta.layers.length
  ) {
    await clearCanvasRecovery();
    return null;
  }
  const sizes = obj.layerBlobs.map((b) => (b instanceof Blob ? b.size : 0));
  if (!hasRecoverableCanvasContent(meta, sizes)) {
    await clearCanvasRecovery();
    return null;
  }
  return {
    meta,
    layerBlobs: obj.layerBlobs,
    referenceBlob: obj.referenceBlob instanceof Blob ? obj.referenceBlob : null,
  };
}

export async function peekCanvasRecoverySummary(): Promise<CanvasRecoverySummary | null> {
  const record = await loadCanvasRecovery();
  if (!record) return null;
  return {
    savedAt: record.meta.savedAt,
    canvasWidth: record.meta.canvasWidth,
    canvasHeight: record.meta.canvasHeight,
    layerCount: record.meta.layers.length,
    mode: record.meta.mode,
  };
}
