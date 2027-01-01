import { triggerSync } from "../utils/syncTrigger.js";
import { userScopedKey } from "../utils/ipc.js";
import { serverPrefsAvailable } from "../utils/serverPrefs.js";
import { MODEL_FAMILY_LABELS, familyUsesTagPrompts, modelFamilyLabel } from "../utils/modelFamily.js";
import { registeredFamilies } from "../utils/architectures.js";
import {
  NAI_REF_CHARACTER,
  NAI_REF_CHARACTER_MAIN_OUTFIT,
  NAI_REF_CHARACTER_STYLE,
  NAI_REF_CHARACTER_STYLE_ANY_OUTFIT,
  NAI_REF_OUTFIT,
  NAI_REF_STYLE,
  NOVELAI_MAX_DIRECTOR_REFERENCES,
  novelAiMaxCharacters,
} from "../utils/novelaiModels.js";
import type { CharacterPromptStyle } from "../utils/characterExtract.js";
import { sanitizeGalleryFilename } from "../utils/characterImageExportLogic.js";
import type { CharacterRefFraming } from "../utils/characterPortrait.js";
import {
  addLearnedFact,
  cloneMemory,
  matchLearnedCard,
  mergeMemory,
  sanitizeMemory,
  usualExpression,
  withUsualExpression,
  type CharacterMemoryFile,
  type LearnedMemory,
} from "../utils/characterMemory.js";
import { sanitizeSeen, withSamples, type SamplePictures } from "../utils/sampleCharacters.js";
import yueThumbnail from "../assets/characters/yue-thumbnail.webp?inline";
import yueReference from "../assets/characters/yue-reference.webp?inline";
import { createNovelAiCharacter, generation } from "./generation.svelte.js";
import {
  attachCharacterPreciseReferences,
  patchAttachedCharacterReference,
  removeAttachedCharacterReferences,
  syncAttachedCharacterReferences,
  type AttachCharacterReferencesResult,
} from "../utils/characterPreciseRef.js";
import {
  applyPlainCharacterInsert,
  normalizeBoxCharacterPrompt,
  type CharacterGender,
  type CharacterSceneActionMode,
} from "../utils/characterSceneInsert.js";
import {
  DEFAULT_CHARACTER_SORT_ORDER,
  parseCharacterSortOrder,
  type CharacterSortOrder,
} from "../utils/characterSort.js";

const STORAGE_KEY = "mooshieui.savedCharacters.v1";
/** Per-device view setting, kept out of the synced cards. */
const CARD_SIZE_KEY = "mooshieui.savedCharacters.cardSize";
/** Per-device view setting, kept out of the synced cards. */
const SORT_ORDER_KEY = "mooshieui.savedCharacters.sortOrder";

/** Card picture size range for the Characters tab's size slider, in pixels. */
export const CARD_SIZE_MIN = 48;
export const CARD_SIZE_MAX = 192;
export const CARD_SIZE_DEFAULT = 48;

const SAMPLE_PICTURES: Record<string, SamplePictures> = {
  yue: { thumbnail: yueThumbnail, reference: yueReference },
  "yue-natural": { thumbnail: yueThumbnail, reference: null },
};

/** Every NovelAI model shares one architecture bucket; their tags carry over. */
export const NOVELAI_ARCHITECTURE = "novelai";

/** A Precise Reference image saved on a character card. */
export interface CharacterPreciseReference {
  id: string;
  /** Downscaled thumbnail data URL for card/preview display. */
  thumbnail: string;
  /** Reference-sized WebP data URL encoded to PNG base64 when sent to NovelAI. */
  reference: string;
  /** NovelAI wire description (`character`, `character_mainoutfit`, `style`, `character&style`, `character&style_anyoutfit`, `costume`). */
  description?: string;
  strength?: number;
  fidelity?: number;
  /** Persisted gallery filename when sourced from a gallery or generated image, for full-res export. */
  galleryFilename?: string;
  /** Original generation framing preset when created by MooshieUI. */
  framing?: CharacterRefFraming;
}

/** Stitch-only individual full-body reference saved for multi-character Stitch PR. */
export interface CharacterStitchReference {
  /** Downscaled thumbnail data URL for Character Edit / Stitch UI preview. */
  thumbnail: string;
  /** Reference-sized WebP data URL reused ONLY when stitching multiple characters. */
  reference: string;
  /** Whether created automatically during Stitch PR or explicitly set by the user. */
  source?: "generated" | "manual";
  updatedAt: number;
}

/** In-flight portrait or reference generation claim tied to a card. */
export interface CharacterImageClaim {
  cardId: string;
  target: "portrait" | "reference";
  description?: string;
  enablePr?: boolean;
  framing?: CharacterRefFraming;
}

const VALID_REF_FRAMINGS = new Set<CharacterRefFraming>([
  "full_body",
  "upper_body",
  "portrait",
  "sheet",
]);

const VALID_REF_DESCRIPTIONS = new Set<string>([
  NAI_REF_CHARACTER,
  NAI_REF_CHARACTER_MAIN_OUTFIT,
  NAI_REF_STYLE,
  NAI_REF_CHARACTER_STYLE,
  NAI_REF_CHARACTER_STYLE_ANY_OUTFIT,
  NAI_REF_OUTFIT,
]);

/**
 * A character pulled out of a prompt and kept for reuse. Each one belongs to
 * the architecture it was saved under, because a tag prompt written for SDXL
 * means little to Flux and the reverse.
 */
export interface SavedCharacter {
  id: string;
  name: string;
  /** The text inserted back into a prompt. */
  prompt: string;
  /** What to avoid for this character, inserted into the negative prompt (UC). */
  negative: string;
  /** A `ModelFamily` value, or `NOVELAI_ARCHITECTURE`. */
  architecture: string;
  /** Card thumbnail as a small image data URL, or null for none. */
  thumbnail: string | null;
  /**
   * The same picture at a size NovelAI can read as a Precise Reference, as an
   * image data URL, or null. Made alongside the thumbnail.
   */
  reference: string | null;
  /** Persisted gallery filename when the card picture came from a gallery/portrait image. */
  thumbnailGalleryFilename?: string;
  /**
   * Whether `Use` and Enhance automatically attach this character's Precise
   * Reference image(s). Opt-in because Precise Reference costs Anlas.
   */
  usePreciseReference?: boolean;
  /**
   * Dedicated Precise Reference images stored for this character (up to 8).
   * When empty and `usePreciseReference` is enabled, falls back to the card
   * picture (`reference ?? thumbnail`).
   */
  preciseReferences?: CharacterPreciseReference[];
  /**
   * Stitch-only individual neutral reference reused across multi-character
   * Stitch PR runs. Never attached as a regular Precise Reference.
   */
  stitchReference?: CharacterStitchReference;
  /**
   * The card this one is a variant of (another outfit or look of the same
   * character), or null for a character of its own. Always a top-level card:
   * variants do not nest.
   */
  parentId: string | null;
  /**
   * Memory files: notes on who the character is beyond their look, read by
   * the prompt assistant. A variant shares its parent's (see `memoryOf`), so
   * only top-level cards normally carry any.
   */
  memory: CharacterMemoryFile[];
  /**
   * The facial expression the last portrait was drawn with, so the next one
   * starts from it instead of asking the prompt assistant again.
   */
  expression?: string;
  createdAt: number;
  updatedAt: number;
}

/** Where `insert` put the character. */
export type CharacterInsertResult = "prompt" | "novelai_character" | "duplicate";

function newId(): string {
  return crypto.randomUUID?.() || `${Date.now()}-${Math.random().toString(36).slice(2)}`;
}

/** Append `text` to a comma-separated prompt, dropping a trailing comma first. */
function joinPrompt(current: string, text: string): string {
  const base = current.trim().replace(/,+$/, "").trimEnd();
  return base ? `${base}, ${text}` : text;
}

/** How a character is written for `architecture`: tags, or natural language. */
export function architecturePromptStyle(architecture: string): CharacterPromptStyle {
  return architecture === NOVELAI_ARCHITECTURE || familyUsesTagPrompts(architecture) ? "tags" : "natural";
}

/** Every architecture a card can be copied to, NovelAI first. */
export function characterArchitectures(): string[] {
  return [NOVELAI_ARCHITECTURE, ...Object.keys(MODEL_FAMILY_LABELS), ...registeredFamilies()];
}

/** Display name of an architecture bucket. */
export function architectureLabel(architecture: string): string {
  if (architecture === NOVELAI_ARCHITECTURE) return "NovelAI";
  return modelFamilyLabel(architecture) ?? architecture;
}

function clampCardSize(size: number): number {
  return Math.max(CARD_SIZE_MIN, Math.min(CARD_SIZE_MAX, Math.round(size)));
}

function sanitizeRefDescription(value: unknown): string {
  return typeof value === "string" && VALID_REF_DESCRIPTIONS.has(value) ? value : NAI_REF_CHARACTER;
}

function sanitizeRefNumber(value: unknown, min: number, max: number, fallback: number): number {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.max(min, Math.min(max, value))
    : fallback;
}

function sanitizeRefFraming(value: unknown): CharacterRefFraming | undefined {
  return typeof value === "string" && VALID_REF_FRAMINGS.has(value as CharacterRefFraming)
    ? (value as CharacterRefFraming)
    : undefined;
}

function sanitizeStitchReference(raw: unknown, fallbackNow: number): CharacterStitchReference | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const r = raw as Record<string, unknown>;
  const thumb = typeof r.thumbnail === "string" && r.thumbnail.startsWith("data:image/") ? r.thumbnail : null;
  const ref = typeof r.reference === "string" && r.reference.startsWith("data:image/") ? r.reference : null;
  const image = ref ?? thumb;
  const thumbnail = thumb ?? ref;
  if (!image || !thumbnail) return undefined;
  const source = r.source === "manual" ? "manual" : "generated";
  const updatedAt = typeof r.updatedAt === "number" && Number.isFinite(r.updatedAt) ? r.updatedAt : fallbackNow;
  return { thumbnail, reference: image, source, updatedAt };
}

function sanitizePreciseReferences(raw: unknown): CharacterPreciseReference[] {
  if (!Array.isArray(raw)) return [];
  const out: CharacterPreciseReference[] = [];
  for (const item of raw) {
    if (out.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) break;
    if (!item || typeof item !== "object") continue;
    const r = item as Record<string, unknown>;
    const thumb = typeof r.thumbnail === "string" && r.thumbnail.startsWith("data:image/") ? r.thumbnail : null;
    const ref = typeof r.reference === "string" && r.reference.startsWith("data:image/") ? r.reference : null;
    const image = ref ?? thumb;
    const thumbnail = thumb ?? ref;
    if (!image || !thumbnail) continue;
    const galleryFilename = sanitizeGalleryFilename(r.galleryFilename);
    const framing = sanitizeRefFraming(r.framing);
    out.push({
      id: typeof r.id === "string" && r.id ? r.id : newId(),
      thumbnail,
      reference: image,
      description: sanitizeRefDescription(r.description),
      strength: sanitizeRefNumber(r.strength, 0, 5, 1.0),
      fidelity: sanitizeRefNumber(r.fidelity, 0, 1, 1.0),
      ...(galleryFilename ? { galleryFilename } : {}),
      ...(framing ? { framing } : {}),
    });
  }
  return out;
}

function sanitize(raw: unknown): SavedCharacter | null {
  if (!raw || typeof raw !== "object") return null;
  const c = raw as Record<string, unknown>;
  if (typeof c.name !== "string" || typeof c.prompt !== "string" || typeof c.architecture !== "string") {
    return null;
  }
  if (!c.name.trim() || !c.architecture) return null;
  const now = Date.now();
  const preciseReferences = sanitizePreciseReferences(c.preciseReferences);
  const stitchReference = sanitizeStitchReference(c.stitchReference, now);
  const thumbnail = typeof c.thumbnail === "string" && c.thumbnail.startsWith("data:image/") ? c.thumbnail : null;
  const thumbnailGalleryFilename = thumbnail ? sanitizeGalleryFilename(c.thumbnailGalleryFilename) : undefined;
  return {
    id: typeof c.id === "string" && c.id ? c.id : newId(),
    name: c.name,
    prompt: c.prompt,
    negative: typeof c.negative === "string" ? c.negative : "",
    architecture: c.architecture,
    thumbnail,
    reference: typeof c.reference === "string" && c.reference.startsWith("data:image/") ? c.reference : null,
    ...(thumbnailGalleryFilename ? { thumbnailGalleryFilename } : {}),
    usePreciseReference: typeof c.usePreciseReference === "boolean" ? c.usePreciseReference : false,
    ...(preciseReferences.length > 0 ? { preciseReferences } : {}),
    ...(stitchReference ? { stitchReference } : {}),
    parentId: typeof c.parentId === "string" && c.parentId ? c.parentId : null,
    memory: sanitizeMemory(c.memory),
    ...(typeof c.expression === "string" && c.expression.trim() ? { expression: c.expression.trim().slice(0, 200) } : {}),
    createdAt: typeof c.createdAt === "number" ? c.createdAt : now,
    updatedAt: typeof c.updatedAt === "number" ? c.updatedAt : now,
  };
}

function sanitizeList(raw: unknown): SavedCharacter[] {
  if (!Array.isArray(raw)) return [];
  const list = raw.map(sanitize).filter((c): c is SavedCharacter => c !== null);
  // A variant whose parent is gone, or is itself a variant, or sits under
  // another architecture, stands on its own rather than vanishing from view.
  const tops = new Map(list.filter((c) => !c.parentId).map((c) => [c.id, c.architecture]));
  return list.map((c) =>
    c.parentId && tops.get(c.parentId) !== c.architecture ? { ...c, parentId: null } : c,
  );
}

/** The JSON file Export writes and Import reads. */
export const CHARACTER_EXPORT_FORMAT = "mooshieui.characters";

/** A new card in `architecture`, before it is added. */
export interface NewCharacter {
  name: string;
  prompt: string;
  negative: string;
  thumbnail?: string | null;
  reference?: string | null;
  thumbnailGalleryFilename?: string;
  usePreciseReference?: boolean;
  preciseReferences?: CharacterPreciseReference[];
  stitchReference?: CharacterStitchReference;
  parentId?: string | null;
  memory?: CharacterMemoryFile[];
}

class SavedCharactersStore {
  characters = $state<SavedCharacter[]>([]);
  /**
   * Portraits or references being generated: prompt id to the card and target.
   * Kept in memory only, like other generation claims: a queued job does not
   * outlive the app.
   */
  portraitClaims = $state<Record<string, CharacterImageClaim>>({});
  /** Side of a card's picture in the Characters tab, in pixels. */
  cardSize = $state(CARD_SIZE_DEFAULT);
  /** Per-device display sort order for saved characters and pickers. */
  sortOrder = $state<CharacterSortOrder>(DEFAULT_CHARACTER_SORT_ORDER);
  /** Queued browser/clipboard image waiting for CharactersPanel to run image extraction. */
  pendingImageExtract = $state<{ bytes: Uint8Array; filename: string } | null>(null);
  /** True while a one-click character + sheet creation from active Precise References is submitting. */
  creatingFromPreciseRefs = $state(false);
  /**
   * Sample characters already added for this user (see `sampleCharacters.ts`),
   * so one deleted stays deleted. Saved and synced with the cards.
   */
  private seenSamples: string[] = [];
  private quotaWarned = false;

  constructor() {
    this.loadSettings();
    this.loadCardSize();
    this.loadSortOrder();
  }

  /** Add the sample characters this user has not had yet. True when any were. */
  private addSamples(): boolean {
    const result = withSamples(this.characters, this.seenSamples, SAMPLE_PICTURES, Date.now());
    if (!result.changed) return false;
    this.seenSamples = result.seen;
    this.characters = sanitizeList(result.characters);
    return true;
  }

  private loadCardSize(): void {
    try {
      const raw = Number(localStorage.getItem(userScopedKey(CARD_SIZE_KEY)));
      if (Number.isFinite(raw) && raw > 0) this.cardSize = clampCardSize(raw);
    } catch {
      // Storage unavailable: keep the default.
    }
  }

  /** Set and keep the card picture size. */
  setCardSize(size: number): void {
    this.cardSize = clampCardSize(size);
    try {
      localStorage.setItem(userScopedKey(CARD_SIZE_KEY), String(this.cardSize));
    } catch {
      // Storage unavailable: the size lasts for this session.
    }
  }

  private loadSortOrder(): void {
    try {
      const raw = localStorage.getItem(userScopedKey(SORT_ORDER_KEY));
      this.sortOrder = parseCharacterSortOrder(raw);
    } catch {
      // Storage unavailable: keep the default.
    }
  }

  /** Set and keep the character display sort order. */
  setSortOrder(order: CharacterSortOrder): void {
    this.sortOrder = parseCharacterSortOrder(order);
    try {
      localStorage.setItem(userScopedKey(SORT_ORDER_KEY), this.sortOrder);
    } catch {
      // Storage unavailable: the sort order lasts for this session.
    }
  }

  /**
   * Architecture of the selected model, or null when it is not known yet (no
   * model picked, or detection has not resolved), since a character saved
   * there could never be shown again.
   */
  get currentArchitecture(): string | null {
    if (generation.isNovelAi) return NOVELAI_ARCHITECTURE;
    const family = generation.modelFamily;
    return family && family !== "unknown" ? family : null;
  }

  /** Characters saved for the selected model's architecture, newest first. */
  get currentCharacters(): SavedCharacter[] {
    const arch = this.currentArchitecture;
    if (!arch) return [];
    return this.characters
      .filter((c) => c.architecture === arch)
      .sort((a, b) => b.updatedAt - a.updatedAt);
  }

  private prepareNewCharacters(extracted: NewCharacter[], architecture: string): SavedCharacter[] {
    const now = Date.now();
    const taken = new Set(
      this.characters.filter((c) => c.architecture === architecture).map((c) => c.name.toLowerCase()),
    );
    const created: SavedCharacter[] = [];
    for (const item of extracted) {
      let name = item.name.trim();
      for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${item.name.trim()} ${n}`;
      taken.add(name.toLowerCase());
      const cleanRefs = item.preciseReferences ? sanitizePreciseReferences(item.preciseReferences) : [];
      const cleanStitchRef = item.stitchReference ? sanitizeStitchReference(item.stitchReference, now) : undefined;
      const thumbnail = item.thumbnail ?? null;
      const thumbnailGalleryFilename = thumbnail ? sanitizeGalleryFilename(item.thumbnailGalleryFilename) : undefined;
      created.push({
        id: newId(),
        name,
        prompt: item.prompt,
        negative: item.negative,
        architecture,
        thumbnail,
        reference: item.reference ?? null,
        ...(thumbnailGalleryFilename ? { thumbnailGalleryFilename } : {}),
        usePreciseReference: typeof item.usePreciseReference === "boolean" ? item.usePreciseReference : false,
        ...(cleanRefs.length > 0 ? { preciseReferences: cleanRefs } : {}),
        ...(cleanStitchRef ? { stitchReference: cleanStitchRef } : {}),
        parentId: item.parentId ?? null,
        memory: item.memory ? cloneMemory(item.memory) : [],
        createdAt: now,
        updatedAt: now,
      });
    }
    return created;
  }

  /**
   * Create and persist a single character card under `architecture`, returning
   * the newly created record.
   */
  createCharacter(item: NewCharacter, architecture: string): SavedCharacter {
    const [created] = this.prepareNewCharacters([item], architecture);
    this.characters = [...this.characters, created];
    this.saveSettings();
    return created;
  }

  /**
   * Save characters under `architecture` as new cards. Duplicates of saved
   * cards are sorted out before this by the Characters tab's review; a name
   * already taken there gets a number so two cards never share one.
   * Returns how many were added.
   */
  saveExtracted(extracted: NewCharacter[], architecture: string): number {
    const created = this.prepareNewCharacters(extracted, architecture);
    if (created.length > 0) {
      this.characters = [...this.characters, ...created];
      this.saveSettings();
    }
    return created.length;
  }

  /** Empty name or prompt keeps the old one; an empty negative clears it. */
  update(id: string, patch: { name?: string; prompt?: string; negative?: string }): void {
    const name = patch.name?.trim();
    const prompt = patch.prompt?.trim();
    const negative = patch.negative?.trim();
    this.characters = this.characters.map((c) =>
      c.id === id
        ? {
            ...c,
            ...(name ? { name } : {}),
            ...(prompt ? { prompt } : {}),
            ...(negative !== undefined ? { negative } : {}),
            updatedAt: Date.now(),
          }
        : c,
    );
    this.saveSettings();
  }

  /**
   * Set a card's thumbnail and its reference-sized copy, or clear both (null).
   * Changes nothing else about it.
   */
  /** Remember the expression a portrait of card `id` was drawn with ("" forgets it). */
  setExpression(id: string, expression: string): void {
    const clean = expression.trim().slice(0, 200);
    const card = this.characters.find((c) => c.id === id);
    if (!card || (card.expression ?? "") === clean) return;
    this.characters = this.characters.map((c) => {
      if (c.id !== id) return c;
      const next: SavedCharacter = { ...c, expression: clean };
      if (!clean) delete next.expression;
      return next;
    });
    this.saveSettings();
  }

  /**
   * Keep a portrait's expression in the character's memory as their usual
   * expression, so Enhance draws the same face. A variant only fills it in
   * when its parent has none, since the notes are the parent's.
   */
  rememberExpression(card: SavedCharacter, expression: string): void {
    const owner = this.memoryOwner(card);
    if (owner.id !== card.id && usualExpression(owner.memory)) return;
    const next = withUsualExpression(owner.memory, expression);
    if (next) this.setMemory(owner.id, next);
  }

  /**
   * Set a card's thumbnail and its reference-sized copy, or clear both (null).
   * Changes nothing else about it.
   */
  setThumbnail(
    id: string,
    thumbnail: string | null,
    reference: string | null = null,
    galleryFilename: string | null = null,
  ): void {
    const prevCard = this.characters.find((c) => c.id === id);
    const cleanGallery = thumbnail ? sanitizeGalleryFilename(galleryFilename) : undefined;
    this.characters = this.characters.map((c) => {
      if (c.id !== id) return c;
      const next: SavedCharacter = { ...c, thumbnail, reference: thumbnail ? reference : null };
      if (cleanGallery) next.thumbnailGalleryFilename = cleanGallery;
      else delete next.thumbnailGalleryFilename;
      return next;
    });
    this.saveSettings();
    const updated = this.characters.find((c) => c.id === id);
    if (prevCard && updated) {
      void syncAttachedCharacterReferences(updated, { previousSources: [prevCard] });
    }
  }

  /** Record `galleryFilename` once async persistence finishes, if the thumbnail has not changed since. */
  setThumbnailGalleryFilename(id: string, expectedThumbnail: string, galleryFilename: string): void {
    const clean = sanitizeGalleryFilename(galleryFilename);
    if (!clean) return;
    let changed = false;
    this.characters = this.characters.map((c) => {
      if (c.id !== id || c.thumbnail !== expectedThumbnail || c.thumbnailGalleryFilename === clean) {
        return c;
      }
      changed = true;
      return { ...c, thumbnailGalleryFilename: clean };
    });
    if (changed) this.saveSettings();
  }

  /** Enable or disable Precise Reference for `id`, attaching or clearing it immediately. */
  async setUsePreciseReference(
    id: string,
    enabled: boolean,
    opts?: { forceReplaceVibes?: boolean },
  ): Promise<AttachCharacterReferencesResult | null> {
    const card = this.characters.find((c) => c.id === id);
    if (!card) return null;
    if (Boolean(card.usePreciseReference) !== enabled) {
      this.characters = this.characters.map((c) =>
        c.id === id ? { ...c, usePreciseReference: enabled } : c,
      );
      this.saveSettings();
    }
    if (!enabled) {
      await removeAttachedCharacterReferences(id, {
        legacySources: [card, ...(card.preciseReferences ?? [])],
      });
      return null;
    }
    const updated = this.characters.find((c) => c.id === id);
    if (!updated) return null;
    return await attachCharacterPreciseReferences([updated], {
      requireEnabled: false,
      forceReplaceVibes: opts?.forceReplaceVibes ?? true,
      autoAttached: false,
      preserveOverrides: true,
    });
  }

  /**
   * Set or clear card `id`'s stitch-only individual character reference.
   * Never attaches to `director_references` and never bumps `updatedAt`.
   */
  setStitchReference(id: string, stitchRef: CharacterStitchReference | null): void {
    const card = this.characters.find((c) => c.id === id);
    if (!card) return;
    const clean = stitchRef ? sanitizeStitchReference(stitchRef, Date.now()) : undefined;
    if (!clean && !card.stitchReference) return;
    this.characters = this.characters.map((c) => {
      if (c.id !== id) return c;
      const next: SavedCharacter = { ...c };
      if (clean) next.stitchReference = clean;
      else delete next.stitchReference;
      return next;
    });
    this.saveSettings();
  }

  /**
   * Append one or more Precise Reference images onto card `id` (up to `NOVELAI_MAX_DIRECTOR_REFERENCES`),
   * deduplicating exact reference data URLs. Does not bump `updatedAt`.
   */
  addPreciseReferences(
    id: string,
    items: ReadonlyArray<{
      thumbnail: string;
      reference: string;
      description?: string;
      strength?: number;
      fidelity?: number;
      galleryFilename?: string;
      framing?: CharacterRefFraming;
    }>,
    opts?: { enablePr?: boolean },
  ): { added: CharacterPreciseReference[]; duplicates: number; hitCap: boolean } {
    const card = this.characters.find((c) => c.id === id);
    if (!card) return { added: [], duplicates: 0, hitCap: false };
    const previousSources = [card, ...(card.preciseReferences ?? [])];
    const existing = card.preciseReferences ?? [];
    const nextRefs = [...existing];
    const added: CharacterPreciseReference[] = [];
    let duplicates = 0;
    let hitCap = false;
    for (const item of items) {
      if (nextRefs.length >= NOVELAI_MAX_DIRECTOR_REFERENCES) {
        hitCap = true;
        break;
      }
      if (!item.reference.startsWith("data:image/") || !item.thumbnail.startsWith("data:image/")) {
        continue;
      }
      if (nextRefs.some((r) => r.reference === item.reference)) {
        duplicates += 1;
        continue;
      }
      const cleanGallery = sanitizeGalleryFilename(item.galleryFilename);
      const cleanFraming = sanitizeRefFraming(item.framing);
      const entry: CharacterPreciseReference = {
        id: newId(),
        thumbnail: item.thumbnail,
        reference: item.reference,
        description: sanitizeRefDescription(item.description),
        strength: sanitizeRefNumber(item.strength, 0, 5, 1.0),
        fidelity: sanitizeRefNumber(item.fidelity, 0, 1, 1.0),
        ...(cleanGallery ? { galleryFilename: cleanGallery } : {}),
        ...(cleanFraming ? { framing: cleanFraming } : {}),
      };
      nextRefs.push(entry);
      added.push(entry);
    }
    const shouldEnable = opts?.enablePr === true && !card.usePreciseReference && added.length > 0;
    if (added.length > 0 || shouldEnable) {
      this.characters = this.characters.map((c) =>
        c.id === id
          ? {
              ...c,
              preciseReferences: nextRefs,
              ...(shouldEnable ? { usePreciseReference: true } : {}),
            }
          : c,
      );
      this.saveSettings();
      const updated = this.characters.find((c) => c.id === id);
      if (updated) {
        if (shouldEnable) {
          void attachCharacterPreciseReferences([updated], {
            requireEnabled: false,
            forceReplaceVibes: false,
            autoAttached: false,
            preserveOverrides: true,
          });
        } else {
          void syncAttachedCharacterReferences(updated, { previousSources });
        }
      }
    }
    return { added, duplicates, hitCap };
  }

  updatePreciseReference(
    id: string,
    refId: string,
    patch: Partial<Pick<CharacterPreciseReference, "description" | "strength" | "fidelity">>,
  ): void {
    const card = this.characters.find((c) => c.id === id);
    if (!card?.preciseReferences?.some((r) => r.id === refId)) return;
    this.characters = this.characters.map((c) => {
      if (c.id !== id || !c.preciseReferences) return c;
      return {
        ...c,
        preciseReferences: c.preciseReferences.map((r) => {
          if (r.id !== refId) return r;
          return {
            ...r,
            ...(patch.description !== undefined
              ? { description: sanitizeRefDescription(patch.description) }
              : {}),
            ...(patch.strength !== undefined
              ? { strength: sanitizeRefNumber(patch.strength, 0, 5, r.strength ?? 1.0) }
              : {}),
            ...(patch.fidelity !== undefined
              ? { fidelity: sanitizeRefNumber(patch.fidelity, 0, 1, r.fidelity ?? 1.0) }
              : {}),
          };
        }),
      };
    });
    this.saveSettings();
    patchAttachedCharacterReference(id, refId, patch);
  }

  /** Record `galleryFilename` on an existing Precise Reference once async persistence finishes. */
  setPreciseReferenceGalleryFilename(id: string, refId: string, galleryFilename: string): void {
    const clean = sanitizeGalleryFilename(galleryFilename);
    if (!clean) return;
    let changed = false;
    this.characters = this.characters.map((c) => {
      if (c.id !== id || !c.preciseReferences?.some((r) => r.id === refId)) return c;
      return {
        ...c,
        preciseReferences: c.preciseReferences.map((r) => {
          if (r.id !== refId || r.galleryFilename === clean) return r;
          changed = true;
          return { ...r, galleryFilename: clean };
        }),
      };
    });
    if (changed) this.saveSettings();
  }

  removePreciseReference(id: string, refId: string): void {
    const card = this.characters.find((c) => c.id === id);
    const removed = card?.preciseReferences?.find((r) => r.id === refId);
    if (!card || !removed) return;
    this.characters = this.characters.map((c) => {
      if (c.id !== id || !c.preciseReferences) return c;
      const remaining = c.preciseReferences.filter((r) => r.id !== refId);
      const next: SavedCharacter = { ...c };
      if (remaining.length > 0) next.preciseReferences = remaining;
      else delete next.preciseReferences;
      return next;
    });
    this.saveSettings();
    void removeAttachedCharacterReferences(id, { refId, legacySources: [removed] });
  }

  clearPreciseReferences(id: string): void {
    const card = this.characters.find((c) => c.id === id);
    if (!card?.preciseReferences?.length) return;
    const prevRefs = [...card.preciseReferences];
    this.characters = this.characters.map((c) => {
      if (c.id !== id) return c;
      const next: SavedCharacter = { ...c };
      delete next.preciseReferences;
      return next;
    });
    this.saveSettings();
    void removeAttachedCharacterReferences(id, { legacySources: prevRefs });
  }

  /** Replace card `id`'s Precise Reference list in full (for lossless Undo). */
  setPreciseReferences(id: string, refs: readonly CharacterPreciseReference[]): void {
    const card = this.characters.find((c) => c.id === id);
    if (!card) return;
    const previousSources = [card, ...(card.preciseReferences ?? [])];
    const clean = sanitizePreciseReferences(refs);
    this.characters = this.characters.map((c) => {
      if (c.id !== id) return c;
      const next: SavedCharacter = { ...c };
      if (clean.length > 0) next.preciseReferences = clean;
      else delete next.preciseReferences;
      return next;
    });
    this.saveSettings();
    const updated = this.characters.find((c) => c.id === id);
    if (updated) {
      void syncAttachedCharacterReferences(updated, { previousSources });
    }
  }

  /**
   * The card whose memory files `card` uses: its parent for a variant (the
   * same character in another look), otherwise the card itself.
   */
  memoryOwner(card: SavedCharacter): SavedCharacter {
    if (!card.parentId) return card;
    return this.characters.find((c) => c.id === card.parentId) ?? card;
  }

  /** The memory files `card` uses. */
  memoryOf(card: SavedCharacter): CharacterMemoryFile[] {
    return this.memoryOwner(card).memory;
  }

  /** `cards` with the memory each one uses and whose it is, for `memoryForRequest`. */
  withMemory(cards: readonly SavedCharacter[]): (SavedCharacter & { ownerId: string })[] {
    return cards.map((c) => {
      const owner = this.memoryOwner(c);
      return { ...c, ownerId: owner.id, memory: owner.memory };
    });
  }

  /**
   * Replace card `id`'s memory files. Leaves `updatedAt` alone so notes do
   * not move the card to the front of the list.
   */
  setMemory(id: string, memory: CharacterMemoryFile[]): void {
    const clean = sanitizeMemory(memory);
    this.characters = this.characters.map((c) => (c.id === id ? { ...c, memory: clean } : c));
    this.saveSettings();
  }

  /**
   * Save the facts Enhance worked out into the memory of the characters they
   * name, so the next prompt reads them instead of working them out again.
   * Only `cards` (the ones the request referred to) can be written. Returns
   * what was saved, as "Name (file.md)", and an undo; null when nothing was.
   */
  learnMemory(
    learned: readonly LearnedMemory[],
    cards: readonly SavedCharacter[],
  ): { saved: string[]; undo: () => void } | null {
    const before = new Map<string, CharacterMemoryFile[]>();
    const saved = new Set<string>();
    let next = this.characters;
    for (const item of learned) {
      const card = matchLearnedCard(item.name, cards);
      if (!card) continue;
      const ownerId = this.memoryOwner(card).id;
      const owner = next.find((c) => c.id === ownerId);
      const files = owner ? addLearnedFact(owner.memory, item.file, item.fact) : null;
      if (!owner || !files) continue;
      if (!before.has(ownerId)) before.set(ownerId, owner.memory);
      next = next.map((c) => (c.id === ownerId ? { ...c, memory: files } : c));
      saved.add(`${owner.name} (${item.file})`);
    }
    if (saved.size === 0) return null;
    this.characters = next;
    this.saveSettings();
    return {
      saved: [...saved],
      undo: () => {
        this.characters = this.characters.map((c) => (before.has(c.id) ? { ...c, memory: before.get(c.id)! } : c));
        this.saveSettings();
      },
    };
  }

  /** Route the generation `promptId` back to card `id` as its picture when it lands. */
  claimPortrait(promptId: string, id: string): void {
    this.portraitClaims = {
      ...this.portraitClaims,
      [promptId]: { cardId: id, target: "portrait" },
    };
  }

  /** Route the generation `promptId` back to card `id` as a saved Precise Reference when it lands. */
  claimReference(
    promptId: string,
    id: string,
    opts?: { description?: string; enablePr?: boolean; framing?: CharacterRefFraming },
  ): void {
    this.portraitClaims = {
      ...this.portraitClaims,
      [promptId]: {
        cardId: id,
        target: "reference",
        ...(opts?.description ? { description: sanitizeRefDescription(opts.description) } : {}),
        ...(opts?.enablePr !== undefined ? { enablePr: opts.enablePr } : {}),
        ...(opts?.framing ? { framing: opts.framing } : {}),
      },
    };
  }

  /** Consume and return the portrait/reference claim for `promptId`, if any. */
  resolveImageClaim(promptId: string): CharacterImageClaim | null {
    const claim = this.portraitClaims[promptId];
    if (claim === undefined) return null;
    const { [promptId]: _, ...rest } = this.portraitClaims;
    this.portraitClaims = rest;
    return claim;
  }

  /** The card a finished or failed generation was a portrait for, consuming the claim. */
  resolvePortrait(promptId: string): string | null {
    return this.resolveImageClaim(promptId)?.cardId ?? null;
  }

  /** Forget every portrait claim (the queue was cleared). */
  dropPortraitClaims(): void {
    if (Object.keys(this.portraitClaims).length > 0) this.portraitClaims = {};
  }

  /** Prompt ids of the portraits or references being made for card `id`. */
  portraitPromptIds(id: string): string[] {
    return Object.entries(this.portraitClaims)
      .filter(([, claim]) => claim.cardId === id)
      .map(([promptId]) => promptId);
  }

  requestImageExtract(bytes: Uint8Array, filename: string): void {
    this.pendingImageExtract = { bytes, filename };
  }

  takePendingImageExtract(): { bytes: Uint8Array; filename: string } | null {
    const next = this.pendingImageExtract;
    this.pendingImageExtract = null;
    return next;
  }

  /** Capture a deep snapshot of saved cards for undo-restore after deletion. */
  snapshot(): SavedCharacter[] {
    return this.characters.map((c) => ({
      ...c,
      memory: cloneMemory(c.memory),
      ...(c.preciseReferences
        ? { preciseReferences: c.preciseReferences.map((r) => ({ ...r })) }
        : {}),
      ...(c.stitchReference
        ? { stitchReference: { ...c.stitchReference } }
        : {}),
    }));
  }

  /** Restore a previously captured card snapshot and persist it. */
  restore(snapshot: SavedCharacter[]): void {
    this.characters = sanitizeList(snapshot);
    this.saveSettings();
  }

  /**
   * Delete a card. Its variants stay, as characters of their own, each with a
   * copy of the memory they were sharing.
   */
  remove(id: string): void {
    this.removeMany([id]);
  }

  /**
   * Delete multiple cards in one pass. Surviving variants whose parent was
   * deleted stay as standalone cards carrying a copy of the removed parent's
   * shared memory. Returns the number of deleted cards.
   */
  removeMany(ids: Iterable<string>): number {
    const idSet = new Set(ids);
    if (idSet.size === 0) return 0;
    const removedById = new Map<string, SavedCharacter>();
    for (const c of this.characters) {
      if (idSet.has(c.id)) removedById.set(c.id, c);
    }
    if (removedById.size === 0) return 0;

    this.characters = this.characters
      .filter((c) => !idSet.has(c.id))
      .map((c) => {
        if (!c.parentId || !idSet.has(c.parentId)) return c;
        const removedParent = removedById.get(c.parentId);
        return {
          ...c,
          parentId: null,
          memory: c.memory.length > 0 ? c.memory : cloneMemory(removedParent?.memory ?? []),
        };
      });
    this.saveSettings();
    for (const [id, removedCard] of removedById) {
      void removeAttachedCharacterReferences(id, {
        legacySources: [removedCard, ...(removedCard.preciseReferences ?? [])],
      });
    }
    return removedById.size;
  }

  /** Variants of a top-level card, oldest first. */
  variantsOf(id: string): SavedCharacter[] {
    return this.characters
      .filter((c) => c.parentId === id)
      .sort((a, b) => a.createdAt - b.createdAt);
  }

  /**
   * Start a variant of `character` as a copy with its own name, filed under
   * the top-level card (a variant of a variant is a variant of its parent).
   * Returns the new card's id.
   */
  addVariant(character: SavedCharacter, label: string): string | null {
    const parentId = character.parentId ?? character.id;
    const parent = this.characters.find((c) => c.id === parentId) ?? character;
    const before = new Set(this.characters.map((c) => c.id));
    const added = this.saveExtracted(
      [
        {
          name: `${parent.name} (${label})`,
          prompt: character.prompt,
          negative: character.negative,
          thumbnail: character.thumbnail,
          reference: character.reference,
          thumbnailGalleryFilename: character.thumbnailGalleryFilename,
          parentId,
        },
      ],
      character.architecture,
    );
    if (!added) return null;
    return this.characters.find((c) => !before.has(c.id))?.id ?? null;
  }

  /**
   * File an existing card as a variant of `parentId`, or back as a character
   * of its own (null). Its own variants move up with it.
   */
  setParent(id: string, parentId: string | null): void {
    const parent = parentId ? this.characters.find((c) => c.id === parentId) : null;
    const target = parent?.parentId ?? parent?.id ?? null;
    const card = this.characters.find((c) => c.id === id);
    if (!card || target === id) return;
    // Memory follows the character: a card filed under another brings its
    // notes into the shared ones, and a variant set free keeps a copy.
    const moved = target && !card.parentId ? card.memory : [];
    const freed = !target && card.parentId && card.memory.length === 0 ? cloneMemory(this.memoryOf(card)) : null;
    this.characters = this.characters.map((c) => {
      if (c.id === id) {
        return { ...c, parentId: target, memory: target ? (card.parentId ? c.memory : []) : (freed ?? c.memory) };
      }
      if (target && c.id === target && moved.length > 0) return { ...c, memory: mergeMemory(c.memory, moved) };
      if (target && c.parentId === id) return { ...c, parentId: target };
      return c;
    });
    this.saveSettings();
  }

  /** Every saved card as an Export file. */
  exportJson(): string {
    return JSON.stringify(
      { format: CHARACTER_EXPORT_FORMAT, version: 1, characters: this.characters },
      null,
      2,
    );
  }

  /**
   * Add the cards in an Export file. A card already saved with the same
   * architecture, name and prompt is skipped; anything else is added as new,
   * with variants kept under their imported parent. Null when the file is not
   * an Export file at all.
   */
  importJson(text: string): { added: number; skipped: number } | null {
    let data: unknown;
    try {
      data = JSON.parse(text);
    } catch {
      return null;
    }
    const raw =
      data && typeof data === "object" && Array.isArray((data as { characters?: unknown }).characters)
        ? (data as { characters: unknown[] }).characters
        : Array.isArray(data)
          ? data
          : null;
    if (!raw) return null;
    const incoming = sanitizeList(raw);
    const key = (c: SavedCharacter) =>
      `${c.architecture}\u0000${c.name.trim().toLowerCase()}\u0000${c.prompt.trim().toLowerCase()}`;
    const existing = new Map(this.characters.map((c) => [key(c), c.id]));
    const takenIds = new Set(this.characters.map((c) => c.id));
    // Imported id to the id it ends up with, so variants find their parent
    // whether it was added or was already here.
    const idMap = new Map<string, string>();
    const added: SavedCharacter[] = [];
    // Memory files on a card that is already saved, to add to the saved one.
    const memoryFor = new Map<string, SavedCharacter["memory"]>();
    let skipped = 0;
    const now = Date.now();
    for (const c of incoming) {
      const match = existing.get(key(c));
      if (match) {
        idMap.set(c.id, match);
        if (c.memory.length > 0) memoryFor.set(match, c.memory);
        skipped++;
        continue;
      }
      const id = takenIds.has(c.id) ? newId() : c.id;
      takenIds.add(id);
      idMap.set(c.id, id);
      existing.set(key(c), id);
      added.push({ ...c, id, updatedAt: now });
    }
    if (added.length > 0 || memoryFor.size > 0) {
      const remapped = added.map((c) => ({ ...c, parentId: c.parentId ? (idMap.get(c.parentId) ?? null) : null }));
      const current = this.characters.map((c) => {
        const extra = memoryFor.get(c.id);
        return extra ? { ...c, memory: mergeMemory(c.memory, extra) } : c;
      });
      this.characters = sanitizeList([...current, ...remapped]);
      this.saveSettings();
    }
    return { added: added.length, skipped };
  }

  /** True when the character's text is already in the prompt or an enabled character box. */
  isInPrompt(character: SavedCharacter): boolean {
    const lower = character.prompt.trim().toLowerCase();
    if (!lower) return false;
    if (generation.positivePrompt.toLowerCase().includes(lower)) return true;
    if (!generation.isNovelAi || !generation.novelAiModel?.v4Prompt) return false;
    const boxLower = normalizeBoxCharacterPrompt(character.prompt).toLowerCase();
    return generation.novelaiSettings.characters.some((b) => {
      if (!b.enabled) return false;
      const t = b.prompt.trim().toLowerCase();
      return t === lower || (boxLower !== "" && t === boxLower);
    });
  }

  /**
   * Where a NovelAI V4+ character box can take the character: `replaceBoxIndex`
   * when replacing an explicit box, otherwise the index of an empty box to
   * fill or `-1` for a new one. Null when the character goes into the positive
   * prompt instead (not NovelAI, an older model, or every slot taken).
   */
  boxTarget(replaceBoxIndex?: number | null): { index: number; boxNegative: boolean } | null {
    if (!generation.isNovelAi || !generation.novelAiModel?.v4Prompt) return null;
    const boxes = generation.novelaiSettings.characters;
    const boxNegative = generation.novelAiModel.characterNegatives;
    if (
      replaceBoxIndex != null &&
      replaceBoxIndex >= 0 &&
      replaceBoxIndex < boxes.length
    ) {
      return { index: replaceBoxIndex, boxNegative };
    }
    const empty = boxes.findIndex((b) => b.prompt.trim() === "");
    if (empty !== -1) return { index: empty, boxNegative };
    if (boxes.length < novelAiMaxCharacters(generation.checkpoint)) {
      return { index: -1, boxNegative };
    }
    return null;
  }

  /**
   * Put a saved character into the current prompt as it is. Defaults to `"add"`
   * for multi-character callers; UI scene actions pass `"replace"` or `"add"`
   * explicitly (with optional box/gender targets).
   */
  insert(
    character: SavedCharacter,
    options?: {
      mode?: CharacterSceneActionMode;
      targetBoxIndex?: number | null;
      replaceGender?: CharacterGender | null;
    },
  ): CharacterInsertResult {
    if (this.isInPrompt(character)) return "duplicate";
    const usesBoxes = Boolean(generation.isNovelAi && generation.novelAiModel?.v4Prompt);
    const boxNegative = Boolean(generation.novelAiModel?.characterNegatives);
    const boxes = generation.novelaiSettings.characters.map((c, index) => ({
      index,
      prompt: c.prompt,
      enabled: c.enabled,
    }));
    const applied = applyPlainCharacterInsert({
      prompt: generation.positivePrompt,
      negative: generation.negativePrompt,
      usesBoxes,
      boxNegative,
      boxes,
      maxBoxes: usesBoxes ? novelAiMaxCharacters(generation.checkpoint) : 0,
      character: { prompt: character.prompt, negative: character.negative },
      mode: options?.mode ?? "add",
      targetBoxIndex: options?.targetBoxIndex,
      replaceGender: options?.replaceGender,
      otherSavedCards: this.currentCharacters
        .filter((c) => c.id !== character.id)
        .map((c) => ({ id: c.id, prompt: c.prompt, negative: c.negative })),
    });
    generation.positivePrompt = applied.prompt;
    generation.negativePrompt = applied.negative;
    if (applied.boxWrite) {
      this.writeBox(
        applied.boxWrite.index,
        applied.boxWrite.prompt,
        applied.boxWrite.negative,
        character.id,
      );
    }
    generation.saveSettings();
    return applied.boxWrite ? "novelai_character" : "prompt";
  }

  /**
   * Write a reviewed LLM merge. Only the fields passed are written, so a row
   * the user unticked keeps what is there now. When `opts.replaceBoxIndex` is
   * given, that NovelAI box is updated in place (keeping untouched fields and
   * allowing `characterNegative: ""` to clear the old UC).
   */
  applyMerge(
    fields: {
      prompt?: string;
      negative?: string;
      character?: string;
      characterNegative?: string;
    },
    opts?: { replaceBoxIndex?: number | null },
  ): void {
    if (fields.prompt !== undefined) generation.positivePrompt = fields.prompt;
    if (fields.negative !== undefined) generation.negativePrompt = fields.negative;

    const replaceIdx = opts?.replaceBoxIndex;
    const boxes = generation.novelaiSettings.characters;
    if (
      generation.isNovelAi &&
      generation.novelAiModel?.v4Prompt &&
      replaceIdx != null &&
      replaceIdx >= 0 &&
      replaceIdx < boxes.length
    ) {
      const boxNegative = generation.novelAiModel.characterNegatives;
      const existing = boxes[replaceIdx];
      const nextPrompt = fields.character !== undefined ? fields.character : existing.prompt;
      const nextNeg =
        boxNegative && fields.characterNegative !== undefined
          ? fields.characterNegative
          : existing.negative_prompt;
      if (fields.character !== undefined || (boxNegative && fields.characterNegative !== undefined)) {
        this.writeBox(replaceIdx, nextPrompt, nextNeg);
      }
      generation.saveSettings();
      return;
    }

    const target = fields.character ? this.boxTarget() : null;
    if (target && fields.character) {
      this.writeBox(target.index, fields.character, target.boxNegative ? (fields.characterNegative ?? "") : "");
    } else if (fields.character) {
      // Every slot filled up since the merge ran: fall back to the prompt.
      generation.positivePrompt = joinPrompt(generation.positivePrompt, fields.character);
    }
    generation.saveSettings();
  }

  /** Fill box `index`, or add a new one when it is -1. */
  private writeBox(
    index: number,
    prompt: string,
    negative: string,
    sourceCharacterId?: string,
  ): void {
    const box = {
      prompt,
      negative_prompt: negative,
      ...(sourceCharacterId !== undefined ? { source_character_id: sourceCharacterId } : {}),
    };
    if (index !== -1) {
      generation.updateNovelAiCharacter(index, { ...box, enabled: true });
    } else {
      generation.updateNovelAiSettings({
        characters: [...generation.novelaiSettings.characters, { ...createNovelAiCharacter(), ...box }],
      });
    }
  }

  loadSettings(): void {
    try {
      const raw = localStorage.getItem(userScopedKey(STORAGE_KEY));
      const parsed = raw ? JSON.parse(raw) : null;
      this.characters = sanitizeList(parsed?.characters);
      this.seenSamples = sanitizeSeen(parsed?.samples);
    } catch (e) {
      console.error("Failed to load saved characters:", e);
      return;
    }
    if (this.addSamples()) this.saveSettings();
  }

  private writeLocalCache(): void {
    const key = userScopedKey(STORAGE_KEY);
    try {
      localStorage.setItem(
        key,
        JSON.stringify({ characters: this.characters, samples: this.seenSamples }),
      );
      this.quotaWarned = false;
    } catch (e) {
      const isQuota =
        (typeof DOMException !== "undefined" &&
          e instanceof DOMException &&
          (e.name === "QuotaExceededError" ||
            e.name === "NS_ERROR_DOM_QUOTA_REACHED" ||
            e.code === 22)) ||
        (e as { name?: string } | null)?.name === "QuotaExceededError";
      if (!isQuota) {
        console.error("Failed to save saved characters:", e);
        return;
      }
      if (serverPrefsAvailable) {
        try {
          localStorage.removeItem(key);
        } catch {
          /* ignore */
        }
        if (!this.quotaWarned) {
          this.quotaWarned = true;
          console.warn(
            "Saved characters cache exceeded browser localStorage quota; keeping full data in user prefs.",
          );
        }
        return;
      }
      const slim = this.characters.map((c) => ({
        ...c,
        reference: null,
        preciseReferences: undefined,
        stitchReference: undefined,
      }));
      try {
        localStorage.setItem(
          key,
          JSON.stringify({ characters: slim, samples: this.seenSamples }),
        );
        if (!this.quotaWarned) {
          this.quotaWarned = true;
          console.warn(
            "Saved characters exceeded localStorage quota; stored slim cache without inline references.",
          );
        }
      } catch (slimErr) {
        if (!this.quotaWarned) {
          this.quotaWarned = true;
          console.warn("Saved characters exceeded localStorage quota:", slimErr);
        }
      }
    }
  }

  saveSettings(): void {
    this.writeLocalCache();
    triggerSync();
  }

  collectPrefs(): unknown {
    return { characters: this.characters, samples: this.seenSamples };
  }

  applyServerPrefs(data: any): void {
    try {
      if (!Array.isArray(data?.characters)) return;
      this.characters = sanitizeList(data.characters);
      // A copy saved before samples existed gets them now, once.
      this.seenSamples = sanitizeSeen(data.samples);
      this.addSamples();
      this.writeLocalCache();
    } catch (e) {
      console.error("Failed to apply server prefs (characters):", e);
    }
  }
}

export const savedCharacters = new SavedCharactersStore();
