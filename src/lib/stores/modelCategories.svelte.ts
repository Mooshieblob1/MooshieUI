import {
  DEFAULT_CATEGORY_COLOR,
  MODEL_CATEGORY_PALETTE,
  modelCategoryKey,
  sanitizeModelCategoriesState,
  type ModelCategoriesState,
  type ModelCategoryKind,
  type ModelCategoryTag,
} from "../utils/modelCategorySearch.js";
import { userScopedKey } from "../utils/ipc.js";
import { fetchServerPrefs, serverPrefsAvailable } from "../utils/serverPrefs.js";
import { triggerSync } from "../utils/syncTrigger.js";

const STORAGE_KEY = "mooshieui.model_categories.v1";

function genCategoryId(): string {
  return `mcat_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
}

export interface ModelCategoryTarget {
  kind: ModelCategoryKind;
  filename: string;
}

class ModelCategoriesStore {
  categories = $state<ModelCategoryTag[]>([]);
  assignments = $state<Record<string, string[]>>({});
  modalOpen = $state(false);
  private _initialized = false;

  constructor() {
    this.loadSettings();
  }

  async init(): Promise<void> {
    this.loadSettings();
    if (this._initialized) return;
    this._initialized = true;
    if (!serverPrefsAvailable) return;
    try {
      const result = await fetchServerPrefs();
      if (result.status === "ok" && result.prefs.model_categories !== undefined) {
        this.applyServerPrefs(result.prefs.model_categories);
      }
    } catch (e) {
      console.warn("modelCategories: init fetch failed", e);
    }
  }

  loadSettings(): void {
    try {
      if (typeof localStorage === "undefined") return;
      const raw = localStorage.getItem(userScopedKey(STORAGE_KEY));
      if (!raw) {
        this.categories = [];
        this.assignments = {};
        return;
      }
      const parsed = JSON.parse(raw) as unknown;
      const clean = sanitizeModelCategoriesState(parsed);
      this.categories = clean.categories;
      this.assignments = clean.assignments;
    } catch (e) {
      console.error("Failed to load model categories:", e);
    }
  }

  private persistLocal(): void {
    if (typeof localStorage === "undefined") return;
    const payload: ModelCategoriesState = {
      categories: this.categories,
      assignments: this.assignments,
    };
    localStorage.setItem(userScopedKey(STORAGE_KEY), JSON.stringify(payload));
  }

  saveSettings(): void {
    try {
      this.persistLocal();
      triggerSync();
    } catch (e) {
      console.error("Failed to save model categories:", e);
    }
  }

  get categoryMap(): Map<string, ModelCategoryTag> {
    return new Map(this.categories.map((c) => [c.id, c]));
  }

  get nextSuggestedColor(): string {
    const used = new Set(this.categories.map((c) => c.color.toLowerCase()));
    return (
      MODEL_CATEGORY_PALETTE.find((hex) => !used.has(hex.toLowerCase())) ??
      MODEL_CATEGORY_PALETTE[this.categories.length % MODEL_CATEGORY_PALETTE.length] ??
      DEFAULT_CATEGORY_COLOR
    );
  }

  openModal(): void {
    this.modalOpen = true;
  }

  closeModal(): void {
    this.modalOpen = false;
  }

  createCategory(name: string, color?: string): ModelCategoryTag | null {
    const trimmed = name.trim();
    if (!trimmed) return null;
    const chosenColor =
      typeof color === "string" && /^#[0-9a-fA-F]{3,8}$/.test(color.trim())
        ? color.trim()
        : this.nextSuggestedColor;
    const cat: ModelCategoryTag = {
      id: genCategoryId(),
      name: trimmed,
      color: chosenColor,
    };
    this.categories = [...this.categories, cat];
    this.saveSettings();
    return cat;
  }

  renameCategory(id: string, name: string): boolean {
    const trimmed = name.trim();
    if (!trimmed) return false;
    let changed = false;
    this.categories = this.categories.map((c) => {
      if (c.id !== id) return c;
      if (c.name === trimmed) return c;
      changed = true;
      return { ...c, name: trimmed };
    });
    if (changed) this.saveSettings();
    return changed;
  }

  setCategoryColor(id: string, color: string): boolean {
    const trimmed = color.trim();
    if (!/^#[0-9a-fA-F]{3,8}$/.test(trimmed)) return false;
    let changed = false;
    this.categories = this.categories.map((c) => {
      if (c.id !== id) return c;
      if (c.color === trimmed) return c;
      changed = true;
      return { ...c, color: trimmed };
    });
    if (changed) this.saveSettings();
    return changed;
  }

  moveCategory(id: string, delta: number): boolean {
    if (!Number.isFinite(delta) || delta === 0) return false;
    const idx = this.categories.findIndex((c) => c.id === id);
    if (idx === -1) return false;
    const target = Math.max(0, Math.min(this.categories.length - 1, idx + Math.trunc(delta)));
    if (target === idx) return false;
    const next = [...this.categories];
    const [moved] = next.splice(idx, 1);
    next.splice(target, 0, moved);
    this.categories = next;
    this.saveSettings();
    return true;
  }

  reorderCategories(ids: readonly string[]): boolean {
    if (this.categories.length <= 1) return false;
    const byId = new Map(this.categories.map((c) => [c.id, c]));
    const next: ModelCategoryTag[] = [];
    const seen = new Set<string>();
    for (const id of ids) {
      const cat = byId.get(id);
      if (cat && !seen.has(id)) {
        next.push(cat);
        seen.add(id);
      }
    }
    for (const cat of this.categories) {
      if (!seen.has(cat.id)) {
        next.push(cat);
      }
    }
    const unchanged =
      next.length === this.categories.length &&
      next.every((c, i) => c.id === this.categories[i].id);
    if (unchanged) return false;
    this.categories = next;
    this.saveSettings();
    return true;
  }

  deleteCategory(id: string): boolean {
    if (!this.categories.some((c) => c.id === id)) return false;
    this.categories = this.categories.filter((c) => c.id !== id);
    const nextAssignments: Record<string, string[]> = {};
    for (const [key, catIds] of Object.entries(this.assignments)) {
      const filtered = catIds.filter((cid) => cid !== id);
      if (filtered.length > 0) {
        nextAssignments[key] = filtered;
      }
    }
    this.assignments = nextAssignments;
    this.saveSettings();
    return true;
  }

  toggleAssignment(kind: ModelCategoryKind, filename: string, categoryId: string): boolean {
    if (!this.categories.some((c) => c.id === categoryId)) return false;
    const key = modelCategoryKey(kind, filename);
    const current = this.assignments[key] ?? [];
    const exists = current.includes(categoryId);
    const nextIds = exists
      ? current.filter((id) => id !== categoryId)
      : [...current, categoryId];
    const nextAssignments = { ...this.assignments };
    if (nextIds.length > 0) {
      nextAssignments[key] = nextIds;
    } else {
      delete nextAssignments[key];
    }
    this.assignments = nextAssignments;
    this.saveSettings();
    return !exists;
  }

  setAssignmentsBulk(
    items: readonly ModelCategoryTarget[],
    categoryId: string,
    assigned: boolean,
  ): void {
    if (items.length === 0) return;
    if (assigned && !this.categories.some((c) => c.id === categoryId)) return;
    const nextAssignments = { ...this.assignments };
    let changed = false;

    for (const item of items) {
      const key = modelCategoryKey(item.kind, item.filename);
      const current = nextAssignments[key] ?? [];
      const has = current.includes(categoryId);
      if (assigned && !has) {
        nextAssignments[key] = [...current, categoryId];
        changed = true;
      } else if (!assigned && has) {
        const filtered = current.filter((id) => id !== categoryId);
        if (filtered.length > 0) {
          nextAssignments[key] = filtered;
        } else {
          delete nextAssignments[key];
        }
        changed = true;
      }
    }

    if (changed) {
      this.assignments = nextAssignments;
      this.saveSettings();
    }
  }

  replaceAssignmentsBulk(
    items: readonly ModelCategoryTarget[],
    categoryIds: readonly string[],
  ): void {
    if (items.length === 0) return;
    const validIds = new Set(this.categories.map((c) => c.id));
    const cleaned = Array.from(new Set(categoryIds.filter((id) => validIds.has(id))));
    const nextAssignments = { ...this.assignments };
    for (const item of items) {
      const key = modelCategoryKey(item.kind, item.filename);
      if (cleaned.length > 0) {
        nextAssignments[key] = cleaned;
      } else {
        delete nextAssignments[key];
      }
    }
    this.assignments = nextAssignments;
    this.saveSettings();
  }

  categoriesFor(kind: ModelCategoryKind, filename: string): ModelCategoryTag[] {
    if (!filename) return [];
    const key = modelCategoryKey(kind, filename);
    const ids = this.assignments[key];
    if (!ids || ids.length === 0) return [];
    const idSet = new Set(ids);
    return this.categories.filter((c) => idSet.has(c.id));
  }

  hasCategory(kind: ModelCategoryKind, filename: string, categoryId: string): boolean {
    const key = modelCategoryKey(kind, filename);
    return (this.assignments[key] ?? []).includes(categoryId);
  }

  totalAssignedCount(categoryId: string): number {
    let count = 0;
    for (const ids of Object.values(this.assignments)) {
      if (ids.includes(categoryId)) count++;
    }
    return count;
  }

  countsForItems(items: readonly ModelCategoryTarget[]): {
    byCategory: Record<string, number>;
    uncategorized: number;
  } {
    const validIds = new Set(this.categories.map((c) => c.id));
    const byCategory: Record<string, number> = {};
    let uncategorized = 0;
    for (const item of items) {
      const key = modelCategoryKey(item.kind, item.filename);
      const ids = (this.assignments[key] ?? []).filter((id) => validIds.has(id));
      if (ids.length === 0) {
        uncategorized++;
      } else {
        for (const id of ids) {
          byCategory[id] = (byCategory[id] ?? 0) + 1;
        }
      }
    }
    return { byCategory, uncategorized };
  }

  collectPrefs(): ModelCategoriesState {
    return {
      categories: this.categories,
      assignments: this.assignments,
    };
  }

  applyServerPrefs(data: unknown): void {
    try {
      if (!data) return;
      const clean = sanitizeModelCategoriesState(data);
      this.categories = clean.categories;
      this.assignments = clean.assignments;
      this.persistLocal();
    } catch (e) {
      console.error("modelCategories: applyServerPrefs failed", e);
    }
  }
}

export const modelCategories = new ModelCategoriesStore();
