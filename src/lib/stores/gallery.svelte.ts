import type {
  CompareMode,
  CompareOrientation,
  GenerationMode,
  OutputImage,
} from "../types/index.js";
import {
  listGalleryImageEntries,
  findGalleryVisualDuplicates,
  loadGalleryImage,
  loadGalleryImageDisplay,
  loadGalleryImagePng,
  saveToGallery,
  saveToGalleryBytes,
  saveToGalleryTemp,
  deleteGalleryImage,
  renameGalleryImage,
  saveImageFile,
  embedImageMetadataBytes,
  getOutputImage,
  copyImageToClipboard,
  copyBytesToClipboard,
  copyGalleryImageToClipboard,
  copyFileToClipboard,
  getGalleryImagePath,
  getStorageInfo,
  getLocalVideoServer,
  readImageMetadata,
  copyGalleryFileTo,
  type LocalVideoServerInfo,
  type StorageInfo,
  type VisualDuplicateGroup,
  interrogateGalleryImage,
} from "../utils/api.js";
import { isTauri, isBrowserMode, getAuthToken, userScopedKey } from "../utils/ipc.js";
import { locale } from "./locale.svelte.js";
import { semantic } from "./semantic.svelte.js";
import { generation } from "./generation.svelte.js";
import { progress } from "./progress.svelte.js";
import { createArtistGalleryClient } from "../artist-gallery/client.js";
import { triggerSync } from "../utils/syncTrigger.js";
import { matchesGallerySearch, parseGallerySearch } from "../utils/gallerySearch.js";
import {
  CHARACTER_MATCH_THRESHOLD,
  clampCharacterMatchThreshold,
  detectInUnits,
  imageUnits,
  prepareCards,
  type PromptUnit,
} from "../utils/galleryCharacters.js";
import { savedCharacters } from "./savedCharacters.svelte.js";
import { loadGalleryTags, saveGalleryTags, tagsFromInterrogation } from "../utils/galleryTagCache.js";
import { buildNsfwMatcher, DEFAULT_NSFW_KEYWORDS } from "../utils/galleryNsfw.js";
import { cdnFetch } from "../utils/cdnFetch.js";
import { isMingLayerImage, layerOrderValue } from "../utils/transparentBackdrop.js";
import {
  buildArtistTagIndex,
  detectArtistsInPrompt,
  artistBoardName,
  type ArtistTagIndex,
} from "../artist-gallery/detection.js";
import type { ArtistSearchHit } from "../artist-gallery/types.js";

/** Whether an image carries the prompt it was made with. */
function hasSavedPrompt(image: OutputImage): boolean {
  const metadata = image.metadata;
  return !!(metadata?.positive_prompt?.trim() || metadata?.mooshie_novelai_characters);
}

/**
 * Whether a gallery entry is a video. Keyed off the stored filename rather
 * than a flag, because every path that produces an `OutputImage` already
 * knows the filename and `.mp4` is the only video extension the save
 * pipeline writes.
 */
export function isVideoImage(image: OutputImage): boolean {
  return image.gallery_filename?.toLowerCase().endsWith(".mp4") ?? false;
}

/**
 * Mode segment of a modern gallery filename (`{promptId}__{mode}__{name}`),
 * or undefined for legacy names and the backend's "unknown" placeholder.
 */
function parseGenerationMode(value: string): GenerationMode | undefined {
  switch (value) {
    case "txt2img":
    case "img2img":
    case "inpainting":
    case "outpainting":
    case "image_edit":
    case "video":
      return value;
    default:
      return undefined;
  }
}

/** Convert a gallery filename to a thumbnail URL. In Tauri, uses the custom protocol; in browser, uses the HTTP server. */
export async function thumbnailUrl(filename: string): Promise<string> {
  if (isTauri) {
    const { convertFileSrc } = await import("@tauri-apps/api/core");
    return convertFileSrc(filename, "thumbnail");
  }
  const token = getAuthToken();
  const base = `/internal-api/_thumbnail/${encodeURIComponent(filename)}`;
  return token ? `${base}?token=${encodeURIComponent(token)}` : base;
}

let localVideoServerPromise: Promise<LocalVideoServerInfo | null> | null = null;

function resolveLocalVideoServer(): Promise<LocalVideoServerInfo | null> {
  if (!localVideoServerPromise) {
    localVideoServerPromise = getLocalVideoServer().catch((err) => {
      console.warn("[gallery] Failed to start local video server, falling back to gallery://", err);
      localVideoServerPromise = null;
      return null;
    });
  }
  return localVideoServerPromise;
}

/** Convert a gallery filename to a full-resolution image or streaming video URL. */
async function fullImageUrl(filename: string): Promise<string> {
  if (isTauri) {
    if (filename.toLowerCase().endsWith(".mp4")) {
      const server = await resolveLocalVideoServer();
      if (server) {
        return `${server.base_url}/video/${encodeURIComponent(filename)}?token=${encodeURIComponent(server.token)}`;
      }
    }
    const { convertFileSrc } = await import("@tauri-apps/api/core");
    return convertFileSrc(filename, "gallery");
  }
  const token = getAuthToken();
  const base = `/internal-api/_gallery/${encodeURIComponent(filename)}`;
  return token ? `${base}?token=${encodeURIComponent(token)}` : base;
}

/**
 * Whether this browser-mode page was loaded from the machine running the
 * server (a loopback host). Only such a client may use the server's native
 * clipboard; the server refuses it to every other caller.
 */
function pageIsOnServerHost(): boolean {
  const host = window.location.hostname.toLowerCase().replace(/^\[|\]$/g, "");
  return host === "localhost" || host.endsWith(".localhost") || host === "::1" || host.startsWith("127.");
}

/** Convert a temp filename to a browser-loadable URL, including auth token in browser mode. */
function tempImageUrl(filename: string, params?: Record<string, string>): string {
  const query = new URLSearchParams(params ?? {});
  const token = getAuthToken();
  if (token) query.set("token", token);
  const suffix = query.toString();
  return `/internal-api/_temp_image/${encodeURIComponent(filename)}${suffix ? `?${suffix}` : ""}`;
}

/** Show a native save dialog. Returns the chosen path, or null. Tauri-only; browser falls back to download. */
async function showSaveDialog(defaultPath: string, extensions: string[]): Promise<string | null> {
  if (isTauri) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    return save({ defaultPath, filters: [{ name: "Images", extensions }] });
  }
  // Browser mode: not used for MVP1 — callers should use browser download instead
  return null;
}

/** Trigger a file download in the browser using a temporary anchor element. */
function triggerBrowserDownload(data: Uint8Array, filename: string, mimeType: string) {
  const buffer = new ArrayBuffer(data.byteLength);
  new Uint8Array(buffer).set(data);
  const blob = new Blob([buffer], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

async function blobToBytes(blob: Blob): Promise<number[]> {
  const buffer = await blob.arrayBuffer();
  return Array.from(new Uint8Array(buffer));
}

/** True when bytes are a PNG file (not JPEG/WebP mislabeled as PNG). */
function isPngBytes(bytes: ArrayLike<number>): boolean {
  return (
    bytes.length >= 8
    && bytes[0] === 0x89
    && bytes[1] === 0x50
    && bytes[2] === 0x4e
    && bytes[3] === 0x47
    && bytes[4] === 0x0d
    && bytes[5] === 0x0a
    && bytes[6] === 0x1a
    && bytes[7] === 0x0a
  );
}

function pngBlobFromBytes(bytes: number[]): Blob {
  const buffer = new ArrayBuffer(bytes.length);
  new Uint8Array(buffer).set(bytes);
  return new Blob([buffer], { type: "image/png" });
}

const PNG_SAVE_EXTENSIONS = ["png"];
const PNG_NORMALIZED_EXTENSION_RE = /\.(jxl|webp|jpe?g)$/i;

function pngNormalizedFilename(filename: string): string {
  return filename.replace(PNG_NORMALIZED_EXTENSION_RE, ".png");
}

const WEBP_SAVE_EXTENSIONS = ["webp"];
const MP4_SAVE_EXTENSIONS = ["mp4"];
const WEBP_NORMALIZED_EXTENSION_RE = /\.(jxl|png|jpe?g)$/i;

/**
 * WebP gallery files are exported as-is rather than transcoded to PNG: the
 * format is universally readable and the file already carries its metadata
 * (EXIF UserComment plus, in stealth mode, the alpha LSBs).
 */
function webpNormalizedFilename(filename: string): string {
  return WEBP_NORMALIZED_EXTENSION_RE.test(filename)
    ? filename.replace(WEBP_NORMALIZED_EXTENSION_RE, ".webp")
    : filename;
}

function isWebpGalleryFile(filename: string | undefined): boolean {
  return filename?.toLowerCase().endsWith(".webp") ?? false;
}

const GALLERY_BOARDS_KEY = "mooshieui.gallery.boards.v1";
const GALLERY_BOARD_NAMES_KEY = "mooshieui.gallery.boardNames.v1";
const GALLERY_SHOW_GEN_TIME_KEY = "mooshieui.gallery.showGenerationTime.v1";
// Per LAN account (`userScopedKey`): `boardFilter` names one of the account's
// own boards.
const GALLERY_PREFS_KEY = "mooshieui.gallery.prefs.v1";
const GALLERY_FAVOURITES_KEY = "mooshieui.gallery.favourites.v1";
const GALLERY_RATINGS_KEY = "mooshieui.gallery.ratings.v1";
const GALLERY_NSFW_KEY = "mooshieui.gallery.nsfw.v1";

export type GallerySortBy = "date" | "name" | "size" | "rating";
export type GalleryGroupBy = "none" | "date" | "month" | "mode" | "prompt" | "board" | "character" | "layers";
export type GalleryViewMode = "huge" | "large" | "small" | "details";
/** Which images the NSFW filter keeps: everything, only safe ones, or only flagged ones. */
export type GalleryNsfwFilter = "all" | "hide" | "only";
/** Star ratings run from 1 to this; 0 means unrated. */
export const GALLERY_MAX_RATING = 5;
/** Default Hamming distance threshold for near-duplicate visual matching (0..16). */
export const DEFAULT_VISUAL_DUPLICATE_DISTANCE = 10;
export const VISUAL_DUPLICATE_MAX_DISTANCE = 16;
/** `sourceFilter` value for files saved by MooshieUI itself, as opposed to a linked folder. */
export const GALLERY_SOURCE_OWN = "gallery";

function readJson(key: string): unknown {
  try {
    const raw = localStorage.getItem(userScopedKey(key));
    return raw ? JSON.parse(raw) : undefined;
  } catch (e) {
    console.error(`Failed to load ${key}:`, e);
    return undefined;
  }
}

function writeJson(key: string, value: unknown) {
  try {
    localStorage.setItem(userScopedKey(key), JSON.stringify(value));
  } catch (e) {
    console.error(`Failed to save ${key}:`, e);
  }
}

/** Keep the entries of a persisted map whose values pass `valid`. */
function filterRecord<T>(value: unknown, valid: (v: unknown) => v is T): Record<string, T> {
  const out: Record<string, T> = {};
  if (!value || typeof value !== "object" || Array.isArray(value)) return out;
  for (const [key, v] of Object.entries(value as Record<string, unknown>)) {
    if (valid(v)) out[key] = v;
  }
  return out;
}

const isTrue = (v: unknown): v is true => v === true;
const isBool = (v: unknown): v is boolean => typeof v === "boolean";
const isRating = (v: unknown): v is number =>
  typeof v === "number" && Number.isInteger(v) && v >= 1 && v <= GALLERY_MAX_RATING;

type ToastType = "success" | "error" | "info" | "warning";
export type ToastAction = {
  label: string;
  onAction: () => void;
  /** Whether clicking the action immediately dismisses the toast (defaults to true). */
  dismiss?: boolean;
};
type ToastOptions = {
  persistent?: boolean;
  actionLabel?: string;
  onAction?: () => void;
  actions?: ToastAction[];
  /** Auto-dismiss delay in ms (ignored when persistent). Defaults to 2000. */
  durationMs?: number;
};
type GalleryToast = {
  message: string;
  type: ToastType;
  persistent?: boolean;
  actionLabel?: string;
  onAction?: () => void;
  actions?: ToastAction[];
  durationMs?: number;
};

/**
 * How many variations runs the lightbox remembers.
 *
 * Only runs whose images are still on screen matter, and an unbounded list of
 * prompt ids would outlive every image it describes.
 */
const VARIATION_BATCH_MEMORY = 32;

/**
 * One collator for the name sort: `localeCompare` with options builds a new
 * one on every comparison, which is most of the cost of sorting thousands of
 * names.
 */
const NAME_COLLATOR = new Intl.Collator(undefined, { sensitivity: "base" });

class GalleryStore {
  images = $state<OutputImage[]>([]);
  /** Images generated during this app session (not loaded from disk). */
  sessionImages = $state<OutputImage[]>([]);
  selectedImage = $state<OutputImage | null>(null);
  lastSelectedImage = $state<OutputImage | null>(null);
  /** When set, the lightbox shows this URL instead of selectedImage. */
  lightboxUrl = $state<string | null>(null);
  lightboxOpen = $state(false);
  lightboxLoading = $state(false);
  /**
   * True while the lightbox is showing a whole run as a grid instead of one
   * image.  Decided when the lightbox opens and cleared when it closes, so
   * nothing has to remember it between opens.
   */
  lightboxGrid = $state(false);
  /**
   * prompt_ids of the runs that produced a set of variations, newest last.
   *
   * Once the images land, a variations run is indistinguishable from any other
   * batch -- same prompt id, same count -- so the modal marks its own run here
   * and the lightbox reads the mark.  Session state on purpose: the mark is
   * never written to disk, so a batch reopened after a restart is a plain set
   * of images again, which is all it looks like from the gallery anyway.
   */
  variationBatchIds = $state<string[]>([]);
  /**
   * prompt_ids of runs whose result should take over the open lightbox.
   *
   * An enhance, an upscale or a set of variations started from the lightbox is
   * a request to look at something else, so the result replaces the source
   * there rather than landing silently in the gallery behind it.  Marked at the
   * click, because that is the only moment that knows the lightbox was open and
   * which run it belongs to, and consumed when the images arrive.
   */
  lightboxFollowIds = $state<string[]>([]);
  loading = $state(false);
  refreshing = $state(false);
  private _diskLoadPromise: Promise<boolean> | null = null;
  /** True while a save/download operation is in progress (prevents double-clicks). */
  saving = $state(false);
  toast = $state<GalleryToast | null>(null);
  boardAssignments = $state<Record<string, string>>({});
  customBoards = $state<string[]>([]);
  /** Favourited images, by the same key as `boardAssignments`. */
  favourites = $state<Record<string, true>>({});
  /** Star ratings (1 to GALLERY_MAX_RATING), by the same key as `boardAssignments`. */
  ratings = $state<Record<string, number>>({});
  /**
   * The user's own NSFW calls, by the same key as `boardAssignments`: true
   * marks an image NSFW, false marks it safe. Either one beats the keyword
   * check, so a false positive can be cleared for good.
   */
  nsfwMarks = $state<Record<string, boolean>>({});
  /** Flag unmarked images whose prompt contains one of `nsfwKeywords`. */
  nsfwAutoFlag = $state(true);
  nsfwKeywords = $state<string[]>([...DEFAULT_NSFW_KEYWORDS]);

  // Gallery page view state. Lives here rather than in the page so the
  // lightbox pages through exactly what the grid shows.
  imagesPerRow = $state(5);
  sortBy = $state<GallerySortBy>("date");
  sortDir = $state<"asc" | "desc">("desc");
  groupBy = $state<GalleryGroupBy>("none");
  boardFilter = $state("all");
  /** Show only images a saved character was found in: the character's name, or "all". */
  characterFilter = $state("all");
  /** Minimum character-match score (0.3..1.0) required to attribute a character to an image. */
  characterMatchThreshold = $state(CHARACTER_MATCH_THRESHOLD);
  /** Show only images made more than once with the same prompt, seed and settings. Not remembered. */
  duplicatesOnly = $state(false);
  /** Show only visually near-identical images grouped by perceptual hash distance. Not remembered. */
  visualDuplicatesOnly = $state(false);
  /** Maximum Hamming distance (0..16) for perceptual hash duplicate clustering. */
  visualDuplicateThreshold = $state(DEFAULT_VISUAL_DUPLICATE_DISTANCE);
  visualDuplicatesLoading = $state(false);
  visualDuplicateGroups = $state<VisualDuplicateGroup[]>([]);
  private _visualDuplicatesToken = 0;
  /** The gallery page's filter panel is folded down to the search row. */
  filtersCollapsed = $state(false);
  viewMode = $state<GalleryViewMode>("large");
  /** Search text (see utils/gallerySearch.ts). Not persisted. */
  searchQuery = $state("");
  favouritesOnly = $state(false);
  /** Hide images rated below this; 0 shows everything. */
  minRating = $state(0);
  nsfwFilter = $state<GalleryNsfwFilter>("all");
  /** Blur NSFW thumbnails and hold the lightbox behind a reveal button. */
  blurNsfw = $state(false);
  /** "all", GALLERY_SOURCE_OWN, or the path of one linked folder. */
  sourceFilter = $state("all");
  /** True while embedded metadata is still being read, so search results may be incomplete. */
  hydratingMetadata = $state(false);
  private _nsfwMatcherKey = "";
  private _nsfwMatcher: RegExp | null = null;
  /** Shown as a badge on thumbnails and the lightbox when true; persisted across sessions. */
  showGenerationTime = $state(false);
  /** Storage info from the server (browser mode only). */
  storageInfo = $state<StorageInfo | null>(null);
  /** Lookup map for artist-tag detection.  Populated by loadArtistIndex(). */
  artistTagIndex = $state<ArtistTagIndex>(new Map());
  /** True once the artist index has been fetched at least once. */
  artistIndexReady = $state(false);
  /** True while autoSortByArtist is running. */
  autoSorting = $state(false);
  /** A/B comparison viewer (issue #517). */
  compareOpen = $state(false);
  compareA = $state<OutputImage | null>(null);
  compareB = $state<OutputImage | null>(null);
  compareUrlA = $state<string | null>(null);
  compareUrlB = $state<string | null>(null);
  compareLoading = $state(false);
  /** Blend mode and divider axis, kept across opens within a session. */
  compareMode = $state<CompareMode>("slider");
  compareOrientation = $state<CompareOrientation>("horizontal");
  /** Image held as side A while the user picks the second image to compare. */
  comparePin = $state<OutputImage | null>(null);
  /** Blob URLs this store created for the comparison and must revoke itself. */
  private _compareOwnedUrls = new Set<string>();
  /** Bumped on every open/side change so stale async resolves are discarded. */
  private _compareToken = 0;
  /**
   * Bumped on every lightbox open/close so a load that finishes after the user
   * moved on (an arrow key held down) cannot replace the image now selected.
   */
  private _lightboxToken = 0;
  /**
   * The full-size blob URL openLightbox decoded for the image on screen. The
   * only lightbox URL this store may revoke when it moves on: session blobs and
   * gallery URLs belong to their images.
   */
  private _lightboxOwnedUrl: string | null = null;
  private _toastTimer: ReturnType<typeof setTimeout> | null = null;
  /**
   * Per-image persist promises.  Resolves with the gallery filename once
   * the image has been saved to disk and metadata embedded.  Created up-front
   * in persistImages() so callers (copyToClipboard, openLightbox) can await
   * completion even if persist hasn't finished yet.
   */
  private _persistPromises = new Map<string, Promise<string>>();

  /** Gallery files the server reported saved, by prompt id, from any client.
   *  Lets a page that only watched a prompt (another client queued it) use
   *  the submitter's save instead of writing a second copy. */
  private _savedByPrompt = new Map<string, string[]>();
  private _savedWaiters = new Map<string, Array<() => void>>();

  private _imageKey(img: { prompt_id: string; filename: string }) {
    return `${img.prompt_id}::${img.filename}`;
  }

  /** Return the in-flight persist promise for an image, if save is still pending. */
  getPersistPromise(img: { prompt_id: string; filename: string }): Promise<string> | undefined {
    return this._persistPromises.get(this._imageKey(img));
  }

  constructor() {
    // Leaving the page ends the undo window: the files are deleted now rather
    // than coming back on the next launch.
    if (typeof window !== "undefined") {
      window.addEventListener("pagehide", () => void this.finishPendingDelete());
    }
    this.loadBoardAssignments();
    this.loadCustomBoards();
    this.loadShowGenerationTime();
    this.loadImageFlags();
    void loadGalleryTags().then((tags) => {
      // A scan that finished before the cache was read keeps its newer entries.
      this.detectedTags = { ...tags, ...this.detectedTags };
    });
  }

  private loadImageFlags() {
    this.favourites = filterRecord(readJson(GALLERY_FAVOURITES_KEY), isTrue);
    this.ratings = filterRecord(readJson(GALLERY_RATINGS_KEY), isRating);
    this.applyNsfwPrefs(readJson(GALLERY_NSFW_KEY));
  }

  private applyNsfwPrefs(data: unknown) {
    if (!data || typeof data !== "object") return;
    const prefs = data as { marks?: unknown; autoFlag?: unknown; keywords?: unknown };
    if (prefs.marks !== undefined) this.nsfwMarks = filterRecord(prefs.marks, isBool);
    if (typeof prefs.autoFlag === "boolean") this.nsfwAutoFlag = prefs.autoFlag;
    if (Array.isArray(prefs.keywords)) {
      this.nsfwKeywords = prefs.keywords.filter((k): k is string => typeof k === "string" && !!k.trim());
    }
  }

  private nsfwPrefs() {
    return { marks: this.nsfwMarks, autoFlag: this.nsfwAutoFlag, keywords: this.nsfwKeywords };
  }

  private saveFavourites() {
    writeJson(GALLERY_FAVOURITES_KEY, this.favourites);
    triggerSync();
  }

  private saveRatings() {
    writeJson(GALLERY_RATINGS_KEY, this.ratings);
    triggerSync();
  }

  private saveNsfwPrefs() {
    writeJson(GALLERY_NSFW_KEY, this.nsfwPrefs());
    triggerSync();
  }

  /** Read the gallery page's view settings. Called when the page mounts. */
  loadViewPrefs() {
    const parsed = readJson(GALLERY_PREFS_KEY) as {
      imagesPerRow?: number;
      sortBy?: GallerySortBy;
      sortDir?: "asc" | "desc";
      groupBy?: GalleryGroupBy;
      boardFilter?: string;
      view?: GalleryViewMode;
      favouritesOnly?: boolean;
      minRating?: number;
      nsfwFilter?: GalleryNsfwFilter;
      blurNsfw?: boolean;
      sourceFilter?: string;
      filtersCollapsed?: boolean;
      characterFilter?: string;
      characterMatchThreshold?: number;
      visualDuplicateThreshold?: number;
    } | undefined;
    if (!parsed || typeof parsed !== "object") return;
    if (typeof parsed.imagesPerRow === "number") this.imagesPerRow = Math.max(2, Math.min(8, Math.round(parsed.imagesPerRow)));
    if (parsed.sortBy) this.sortBy = parsed.sortBy;
    if (parsed.sortDir) this.sortDir = parsed.sortDir;
    if (parsed.groupBy) this.groupBy = parsed.groupBy;
    if (parsed.boardFilter) this.boardFilter = parsed.boardFilter;
    if (parsed.view) this.viewMode = parsed.view;
    if (parsed.favouritesOnly !== undefined) this.favouritesOnly = parsed.favouritesOnly;
    if (isRating(parsed.minRating)) this.minRating = parsed.minRating;
    if (parsed.nsfwFilter) this.nsfwFilter = parsed.nsfwFilter;
    if (parsed.blurNsfw !== undefined) this.blurNsfw = parsed.blurNsfw;
    if (parsed.sourceFilter) this.sourceFilter = parsed.sourceFilter;
    if (typeof parsed.characterFilter === "string" && parsed.characterFilter) this.characterFilter = parsed.characterFilter;
    if (typeof parsed.characterMatchThreshold === "number" && Number.isFinite(parsed.characterMatchThreshold)) {
      this.characterMatchThreshold = clampCharacterMatchThreshold(parsed.characterMatchThreshold);
    }
    if (typeof parsed.visualDuplicateThreshold === "number" && Number.isFinite(parsed.visualDuplicateThreshold)) {
      this.visualDuplicateThreshold = Math.max(0, Math.min(VISUAL_DUPLICATE_MAX_DISTANCE, Math.round(parsed.visualDuplicateThreshold)));
    }
    if (parsed.filtersCollapsed !== undefined) this.filtersCollapsed = parsed.filtersCollapsed === true;
  }

  saveViewPrefs() {
    writeJson(GALLERY_PREFS_KEY, {
      imagesPerRow: this.imagesPerRow,
      sortBy: this.sortBy,
      sortDir: this.sortDir,
      groupBy: this.groupBy,
      boardFilter: this.boardFilter,
      view: this.viewMode,
      favouritesOnly: this.favouritesOnly,
      minRating: this.minRating,
      nsfwFilter: this.nsfwFilter,
      blurNsfw: this.blurNsfw,
      sourceFilter: this.sourceFilter,
      filtersCollapsed: this.filtersCollapsed,
      characterFilter: this.characterFilter,
      characterMatchThreshold: this.characterMatchThreshold,
      visualDuplicateThreshold: this.visualDuplicateThreshold,
    });
  }

  /**
   * The key every per-image assignment (board, favourite, rating, NSFW mark)
   * is stored under: the gallery file once the image is saved, the run and
   * file name before that.
   */
  private _assignmentKey(image: OutputImage): string {
    return image.gallery_filename ?? `${image.prompt_id}::${image.filename}`;
  }

  /** Carry an image's assignments over when its key changes (saved to disk, or renamed). */
  private _moveAssignments(from: string, to: string) {
    if (from === to) return;
    const move = <T>(map: Record<string, T>): Record<string, T> | null => {
      if (map[from] === undefined) return null;
      const next = { ...map, [to]: map[from]! };
      delete next[from];
      return next;
    };
    const boards = move(this.boardAssignments);
    if (boards) {
      this.boardAssignments = boards;
      this.saveBoardAssignments();
    }
    const favourites = move(this.favourites);
    if (favourites) {
      this.favourites = favourites;
      this.saveFavourites();
    }
    const ratings = move(this.ratings);
    if (ratings) {
      this.ratings = ratings;
      this.saveRatings();
    }
    const marks = move(this.nsfwMarks);
    if (marks) {
      this.nsfwMarks = marks;
      this.saveNsfwPrefs();
    }
  }

  /** Drop every assignment held for deleted images. */
  private _forgetAssignments(keys: string[]) {
    const drop = <T>(map: Record<string, T>): Record<string, T> | null => {
      if (!keys.some((key) => map[key] !== undefined)) return null;
      const next = { ...map };
      for (const key of keys) delete next[key];
      return next;
    };
    const boards = drop(this.boardAssignments);
    if (boards) {
      this.boardAssignments = boards;
      this.saveBoardAssignments();
    }
    const favourites = drop(this.favourites);
    if (favourites) {
      this.favourites = favourites;
      this.saveFavourites();
    }
    const ratings = drop(this.ratings);
    if (ratings) {
      this.ratings = ratings;
      this.saveRatings();
    }
    const marks = drop(this.nsfwMarks);
    if (marks) {
      this.nsfwMarks = marks;
      this.saveNsfwPrefs();
    }
  }

  isFavourite(image: OutputImage): boolean {
    return this.favourites[this._assignmentKey(image)] === true;
  }

  toggleFavourite(image: OutputImage) {
    const key = this._assignmentKey(image);
    const next = { ...this.favourites };
    if (next[key]) delete next[key];
    else next[key] = true;
    this.favourites = next;
    this.saveFavourites();
  }

  getRating(image: OutputImage): number {
    return this.ratings[this._assignmentKey(image)] ?? 0;
  }

  /** Set a 1 to GALLERY_MAX_RATING star rating; 0 clears it. */
  setRating(image: OutputImage, rating: number) {
    const key = this._assignmentKey(image);
    const next = { ...this.ratings };
    if (isRating(rating)) next[key] = rating;
    else delete next[key];
    this.ratings = next;
    this.saveRatings();
  }

  // --- Bulk edits: one assignment and one save for the whole selection. ---

  setFavouriteMany(images: OutputImage[], favourite: boolean) {
    const next = { ...this.favourites };
    for (const image of images) {
      const key = this._assignmentKey(image);
      if (favourite) next[key] = true;
      else delete next[key];
    }
    this.favourites = next;
    this.saveFavourites();
  }

  /** Set a 1 to GALLERY_MAX_RATING star rating on every image; 0 clears it. */
  setRatingMany(images: OutputImage[], rating: number) {
    const next = { ...this.ratings };
    for (const image of images) {
      const key = this._assignmentKey(image);
      if (isRating(rating)) next[key] = rating;
      else delete next[key];
    }
    this.ratings = next;
    this.saveRatings();
  }

  setNsfwMany(images: OutputImage[], nsfw: boolean) {
    const next = { ...this.nsfwMarks };
    for (const image of images) next[this._assignmentKey(image)] = nsfw;
    this.nsfwMarks = next;
    this.saveNsfwPrefs();
  }

  setBoardMany(images: OutputImage[], board: string) {
    const value = board.trim() || "Unsorted";
    if (value !== "Unsorted") this.addBoard(value);
    const next = { ...this.boardAssignments };
    for (const image of images) next[this._assignmentKey(image)] = value;
    this.boardAssignments = next;
    this.saveBoardAssignments();
  }

  private get nsfwMatcher(): RegExp | null {
    const key = this.nsfwKeywords.join("\n");
    if (key !== this._nsfwMatcherKey) {
      this._nsfwMatcherKey = key;
      this._nsfwMatcher = buildNsfwMatcher(this.nsfwKeywords);
    }
    return this._nsfwMatcher;
  }

  /** The user's own mark if there is one, else the keyword check on the prompt. */
  isNsfw(image: OutputImage): boolean {
    const mark = this.nsfwMarks[this._assignmentKey(image)];
    if (mark !== undefined) return mark;
    if (!this.nsfwAutoFlag) return false;
    const prompt = image.metadata?.positive_prompt;
    return !!prompt && !!this.nsfwMatcher?.test(prompt);
  }

  shouldBlur(image: OutputImage): boolean {
    return this.blurNsfw && this.isNsfw(image);
  }

  toggleNsfw(image: OutputImage) {
    this.nsfwMarks = { ...this.nsfwMarks, [this._assignmentKey(image)]: !this.isNsfw(image) };
    this.saveNsfwPrefs();
  }

  setNsfwAutoFlag(value: boolean) {
    this.nsfwAutoFlag = value;
    this.saveNsfwPrefs();
  }

  setNsfwKeywords(keywords: string[]) {
    this.nsfwKeywords = keywords;
    this.saveNsfwPrefs();
  }

  /** Whether `image` passes the board, source, favourite, rating and NSFW filters and the search. */
  private _passesFilters(
    image: OutputImage,
    terms: ReturnType<typeof parseGallerySearch>,
    repeated: Set<string> | null = null,
    visualDuplicates: Map<string, number> | null = null,
  ): boolean {
    if (repeated) {
      const key = this.duplicateKey(image);
      if (!key || !repeated.has(key)) return false;
    }
    if (visualDuplicates) {
      if (!image.gallery_filename || image.linked_folder || !visualDuplicates.has(image.gallery_filename)) {
        return false;
      }
    }
    if (this.boardFilter !== "all" && this.getBoard(image) !== this.boardFilter) return false;
    if (this.sourceFilter !== "all") {
      const source = image.linked_folder ?? GALLERY_SOURCE_OWN;
      if (source !== this.sourceFilter) return false;
    }
    if (this.characterFilter !== "all" && this.knownCharacters.includes(this.characterFilter)) {
      if (!this.charactersIn(image).includes(this.characterFilter)) return false;
    }
    if (this.favouritesOnly && !this.isFavourite(image)) return false;
    if (this.minRating > 0 && this.getRating(image) < this.minRating) return false;
    if (this.nsfwFilter !== "all" && this.isNsfw(image) !== (this.nsfwFilter === "only")) return false;
    return terms.length === 0 || matchesGallerySearch(terms, image);
  }

  /**
   * The gallery as the gallery page shows it: filtered by board, source,
   * favourites, rating, NSFW and search, then sorted. Not memoized; read it
   * through a `$derived`.
   */
  get visibleImages(): OutputImage[] {
    const terms = semantic.resultsActive ? [] : parseGallerySearch(this.searchQuery);
    const dir = this.sortDir === "asc" ? 1 : -1;
    const byDate = (a: OutputImage, b: OutputImage) => (a.generated_at_ms ?? 0) - (b.generated_at_ms ?? 0);
    const repeated = this.duplicatesOnly ? this._repeatedKeys() : null;
    const visualDuplicates = this.visualDuplicatesOnly ? this.visualDuplicateMap : null;
    const filtered = this.images.filter((image) =>
      this._passesFilters(image, terms, repeated, visualDuplicates),
    );
    if (semantic.resultsActive) {
      return semantic.filterAndRank(filtered);
    }
    return filtered.sort((a, b) => {
      if (this.sortBy === "name") return dir * NAME_COLLATOR.compare(a.filename, b.filename);
      if (this.sortBy === "size") return dir * ((a.file_size_bytes ?? 0) - (b.file_size_bytes ?? 0));
      if (this.sortBy === "rating") {
        return dir * (this.getRating(a) - this.getRating(b) || byDate(a, b));
      }
      return dir * byDate(a, b);
    });
  }

  /** Distinct linked folders among the loaded images, for the source filter. */
  get linkedFolders(): string[] {
    const folders = new Set<string>();
    for (const image of this.images) {
      if (image.linked_folder) folders.add(image.linked_folder);
    }
    return [...folders].sort((a, b) => a.localeCompare(b));
  }

  private loadShowGenerationTime() {
    try {
      this.showGenerationTime = localStorage.getItem(GALLERY_SHOW_GEN_TIME_KEY) === "true";
    } catch (e) {
      console.error("Failed to load showGenerationTime pref:", e);
    }
  }

  setShowGenerationTime(value: boolean) {
    this.showGenerationTime = value;
    try {
      localStorage.setItem(GALLERY_SHOW_GEN_TIME_KEY, String(value));
    } catch (e) {
      console.error("Failed to save showGenerationTime pref:", e);
    }
  }

  private loadBoardAssignments() {
    try {
      const raw = localStorage.getItem(userScopedKey(GALLERY_BOARDS_KEY));
      if (!raw) return;
      const parsed = JSON.parse(raw) as Record<string, string>;
      if (!parsed || typeof parsed !== "object") return;
      this.boardAssignments = parsed;
    } catch (e) {
      console.error("Failed to load gallery boards:", e);
    }
  }

  private saveBoardAssignments() {
    try {
      localStorage.setItem(userScopedKey(GALLERY_BOARDS_KEY), JSON.stringify(this.boardAssignments));
    } catch (e) {
      console.error("Failed to save gallery boards:", e);
    }
    triggerSync();
  }

  private loadCustomBoards() {
    try {
      const raw = localStorage.getItem(userScopedKey(GALLERY_BOARD_NAMES_KEY));
      if (!raw) return;
      const parsed = JSON.parse(raw) as string[];
      if (!Array.isArray(parsed)) return;
      this.customBoards = parsed.filter((name) => !!name && name !== "Unsorted");
    } catch (e) {
      console.error("Failed to load custom boards:", e);
    }
  }

  private saveCustomBoards() {
    try {
      localStorage.setItem(userScopedKey(GALLERY_BOARD_NAMES_KEY), JSON.stringify(this.customBoards));
    } catch (e) {
      console.error("Failed to save custom boards:", e);
    }
  }

  get boards(): string[] {
    const unique = new Set<string>();
    for (const board of this.customBoards) {
      if (board && board !== "Unsorted") unique.add(board);
    }
    for (const board of Object.values(this.boardAssignments)) {
      if (board && board !== "Unsorted") unique.add(board);
    }
    return [...unique].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
  }

  addBoard(name: string) {
    const normalized = name.trim();
    if (!normalized || normalized === "Unsorted") return;
    if (this.customBoards.includes(normalized)) return;
    this.customBoards = [...this.customBoards, normalized].sort((a, b) =>
      a.localeCompare(b, undefined, { sensitivity: "base" })
    );
    this.saveCustomBoards();
  }

  /**
   * Rename a board: every image on it moves to `to`, which may be an existing
   * board (the two merge). Returns false when the name is empty, reserved or
   * unchanged.
   */
  renameBoard(from: string, to: string): boolean {
    const name = to.trim();
    if (!from || from === "Unsorted" || !name || name === "Unsorted" || name === from) return false;
    const next: Record<string, string> = {};
    for (const [key, board] of Object.entries(this.boardAssignments)) {
      next[key] = board === from ? name : board;
    }
    this.customBoards = [...new Set(this.customBoards.map((board) => (board === from ? name : board)).concat(name))]
      .sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
    this.saveCustomBoards();
    this.boardAssignments = next;
    this.saveBoardAssignments();
    if (this.boardFilter === from) this.boardFilter = name;
    return true;
  }

  /** Delete a board. Its images are kept and go back to Unsorted. */
  deleteBoard(name: string) {
    if (!name || name === "Unsorted") return;
    const next: Record<string, string> = {};
    for (const [key, board] of Object.entries(this.boardAssignments)) {
      if (board !== name) next[key] = board;
    }
    this.customBoards = this.customBoards.filter((board) => board !== name);
    this.saveCustomBoards();
    this.boardAssignments = next;
    this.saveBoardAssignments();
    if (this.boardFilter === name) this.boardFilter = "all";
  }

  /** The boards as they stand, to hand back to `restoreBoards` for an Undo. */
  boardSnapshot(): { assignments: Record<string, string>; boards: string[]; filter: string } {
    return { assignments: this.boardAssignments, boards: this.customBoards, filter: this.boardFilter };
  }

  restoreBoards(snapshot: { assignments: Record<string, string>; boards: string[]; filter: string }) {
    this.customBoards = snapshot.boards;
    this.saveCustomBoards();
    this.boardAssignments = snapshot.assignments;
    this.saveBoardAssignments();
    this.boardFilter = snapshot.filter;
  }

  /** Boards Sort by Artist made: they carry the `@artist` name. */
  get artistBoards(): string[] {
    return this.boards.filter((board) => board.startsWith("@"));
  }

  /** Boards named after a saved character, which is what Sort by Character makes. */
  get characterBoards(): string[] {
    const names = new Set(this.knownCharacters.map((name) => name.trim()));
    return this.boards.filter((board) => names.has(board));
  }

  /** Delete several boards at once. Their images are kept and go back to Unsorted. */
  removeBoards(names: string[]) {
    const gone = new Set(names.filter((name) => name && name !== "Unsorted"));
    if (gone.size === 0) return;
    const next: Record<string, string> = {};
    for (const [key, board] of Object.entries(this.boardAssignments)) {
      if (!gone.has(board)) next[key] = board;
    }
    this.customBoards = this.customBoards.filter((board) => !gone.has(board));
    this.saveCustomBoards();
    this.boardAssignments = next;
    this.saveBoardAssignments();
    if (gone.has(this.boardFilter)) this.boardFilter = "all";
  }

  /** Show every image again: clear the search and every filter. Sort, grouping and view stay. */
  resetFilters() {
    this.searchQuery = "";
    this.boardFilter = "all";
    this.sourceFilter = "all";
    this.favouritesOnly = false;
    this.minRating = 0;
    this.nsfwFilter = "all";
    this.duplicatesOnly = false;
    this.visualDuplicatesOnly = false;
    this.characterFilter = "all";
    semantic.clearResults();
  }

  /** How many loaded images sit on each board, Unsorted included. */
  get boardCounts(): Record<string, number> {
    const counts: Record<string, number> = {};
    for (const image of this.images) {
      const board = this.getBoard(image);
      counts[board] = (counts[board] ?? 0) + 1;
    }
    return counts;
  }

  getBoard(image: OutputImage): string {
    return this.boardAssignments[this._assignmentKey(image)] || "Unsorted";
  }

  setBoard(image: OutputImage, board: string) {
    const key = this._assignmentKey(image);
    const value = board.trim() || "Unsorted";
    if (value !== "Unsorted") this.addBoard(value);
    this.boardAssignments = {
      ...this.boardAssignments,
      [key]: value,
    };
    this.saveBoardAssignments();
  }

  // ---------------------------------------------------------------------------
  // Repeated generations
  // ---------------------------------------------------------------------------

  /**
   * What makes two images the same generation: prompt, negative, seed, model,
   * sampler settings and size. Null when the image has no seed on record, so
   * images without metadata are never called duplicates of each other.
   */
  duplicateKey(image: OutputImage): string | null {
    const m = image.metadata;
    if (!m?.seed) return null;
    return [
      m.positive_prompt, m.negative_prompt, m.seed, m.model, m.steps, m.cfg, m.sampler, m.scheduler, m.size,
      m.mooshie_novelai_characters,
    ].map((part) => part ?? "").join("\u0000");
  }

  /**
   * Keys made by more than one run. Images of one batch share a seed and are
   * not copies of each other, so a key only counts once a second run has it.
   */
  private _repeatedKeys(): Set<string> {
    const runs = new Map<string, Set<string | OutputImage>>();
    for (const image of this.images) {
      const key = this.duplicateKey(image);
      if (!key) continue;
      let seen = runs.get(key);
      if (!seen) runs.set(key, (seen = new Set()));
      seen.add(image.prompt_id || image);
    }
    const repeated = new Set<string>();
    for (const [key, seen] of runs) if (seen.size > 1) repeated.add(key);
    return repeated;
  }

  // ---------------------------------------------------------------------------
  // Visual near-duplicates (perceptual hash)
  // ---------------------------------------------------------------------------

  /**
   * Map each active gallery filename to its 0-based visual duplicate group
   * index, keeping only groups with at least two files still present in
   * `this.images`.
   */
  get visualDuplicateMap(): Map<string, number> {
    const map = new Map<string, number>();
    if (this.visualDuplicateGroups.length === 0) return map;
    const present = new Set<string>();
    for (const image of this.images) {
      if (image.gallery_filename && !image.linked_folder) {
        present.add(image.gallery_filename);
      }
    }
    let groupIndex = 0;
    for (const group of this.visualDuplicateGroups) {
      const alive = group.filenames.filter((name) => present.has(name));
      if (alive.length < 2) continue;
      for (const name of alive) map.set(name, groupIndex);
      groupIndex++;
    }
    return map;
  }

  setDuplicatesOnly(enabled: boolean) {
    this.duplicatesOnly = enabled;
    if (enabled) this.visualDuplicatesOnly = false;
  }

  setVisualDuplicatesOnly(enabled: boolean) {
    this.visualDuplicatesOnly = enabled;
    if (enabled) {
      this.duplicatesOnly = false;
      void this.loadVisualDuplicates();
    }
  }

  setVisualDuplicateThreshold(distance: number) {
    const clamped = Number.isFinite(distance)
      ? Math.max(0, Math.min(VISUAL_DUPLICATE_MAX_DISTANCE, Math.round(distance)))
      : DEFAULT_VISUAL_DUPLICATE_DISTANCE;
    if (clamped === this.visualDuplicateThreshold) return;
    this.visualDuplicateThreshold = clamped;
    if (this.visualDuplicatesOnly) void this.loadVisualDuplicates();
  }

  async loadVisualDuplicates() {
    const token = ++this._visualDuplicatesToken;
    this.visualDuplicatesLoading = true;
    try {
      const groups = await findGalleryVisualDuplicates(this.visualDuplicateThreshold);
      if (token !== this._visualDuplicatesToken) return;
      this.visualDuplicateGroups = groups;
    } catch (e) {
      if (token === this._visualDuplicatesToken) {
        console.error("Failed to find visual duplicates:", e);
        this.showToast(locale.t("gallery.visual_duplicates_failed"), "error");
      }
    } finally {
      if (token === this._visualDuplicatesToken) this.visualDuplicatesLoading = false;
    }
  }

  // ---------------------------------------------------------------------------
  // Saved character detection
  // ---------------------------------------------------------------------------

  /** Prepared cards, rebuilt when the saved characters change. */
  private _detectCardsFor: unknown = null;
  private _detectCards: ReturnType<typeof prepareCards> = [];
  /** Card id to the character's display name (a variant reports its parent's). */
  private _detectNames = new Map<string, string>();
  private _knownCharacters: string[] = [];
  /**
   * Per image: the prompt it was read from, that prompt parsed, and the names
   * found for the current cards. The prompt is parsed once; only the matching
   * is redone when the cards or threshold change.
   */
  private _characterCache = new WeakMap<
    OutputImage,
    {
      prompt: string | undefined;
      boxes: string | undefined;
      units: PromptUnit[];
      cards: unknown;
      threshold: number;
      names: string[];
    }
  >();
  /** What detection reads from the saved characters, so edits to anything else keep the cache. */
  private _detectSignature = "";

  private _prepareDetection() {
    const all = savedCharacters.characters;
    if (this._detectCardsFor === all) return;
    this._detectCardsFor = all;
    // A new thumbnail, memory fact or negative prompt changes the list but not
    // who is who: keep the prepared cards, and with them every cached result.
    const signature = all.map((c) => `${c.id}\u0000${c.parentId ?? ""}\u0000${c.name}\u0000${c.prompt}`).join("\u0001");
    if (signature === this._detectSignature) return;
    this._detectSignature = signature;
    const byId = new Map(all.map((c) => [c.id, c]));
    this._detectNames = new Map();
    const names = new Set<string>();
    for (const card of all) {
      const owner = (card.parentId && byId.get(card.parentId)) || card;
      const name = owner.name.trim();
      if (!name) continue;
      this._detectNames.set(card.id, name);
      names.add(name);
    }
    this._detectCards = prepareCards(all.filter((c) => this._detectNames.has(c.id)));
    this._knownCharacters = [...names].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
  }

  /** Names of the saved characters (variants folded into their parent), sorted. */
  get knownCharacters(): string[] {
    this._prepareDetection();
    return this._knownCharacters;
  }

  /**
   * Names of the saved characters found in an image, best match first. Works
   * from the prompt saved in the image, so an image without one has none.
   * Cards with the same name (one per model architecture) count as one character.
   */
  charactersIn(image: OutputImage): string[] {
    this._prepareDetection();
    if (this._detectCards.length === 0) return [];
    // An image with no saved prompt is read from the tags a scan found in it.
    const tagged = hasSavedPrompt(image) ? undefined : this.detectedTags[this._assignmentKey(image)];
    const metadata = tagged ? { positive_prompt: tagged } : image.metadata;
    if (!metadata) return [];
    const prompt = metadata.positive_prompt;
    const boxes = metadata.mooshie_novelai_characters;
    const threshold = this.characterMatchThreshold;
    let cached = this._characterCache.get(image);
    if (cached && cached.prompt === prompt && cached.boxes === boxes) {
      if (cached.cards === this._detectCards && cached.threshold === threshold) return cached.names;
    } else {
      cached = { prompt, boxes, units: imageUnits(metadata), cards: null, threshold, names: [] };
      this._characterCache.set(image, cached);
    }
    const names: string[] = [];
    for (const hit of detectInUnits(cached.units, this._detectCards, threshold)) {
      const name = this._detectNames.get(hit.cardId);
      if (name && !names.includes(name)) names.push(name);
    }
    cached.cards = this._detectCards;
    cached.threshold = threshold;
    cached.names = names;
    return names;
  }

  /** Tagger output for images with no saved prompt, keyed like board assignments. */
  detectedTags = $state<Record<string, string>>({});
  /** A running tagger scan: how far it is. Null when none runs. */
  tagScan = $state<{ done: number; total: number } | null>(null);
  private _tagScanStop = false;

  /**
   * Whether a scan has anything to do for an image: a still in MooshieUI's own
   * gallery folder with no saved prompt, not scanned before.
   */
  needsTagScan(image: OutputImage): boolean {
    if (!image.gallery_filename || image.linked_folder || isVideoImage(image)) return false;
    if (hasSavedPrompt(image)) return false;
    return this.detectedTags[image.gallery_filename] === undefined;
  }

  /**
   * Run the tagger over the images in `images` that need it, one at a time,
   * and keep what it finds. Stops early on `stopTagScan()` or when the tagger
   * keeps failing. Returns how many images were tagged and the last error.
   */
  async scanTags(images: OutputImage[]): Promise<{ scanned: number; error: string | null }> {
    if (this.tagScan) return { scanned: 0, error: null };
    const pending = images.filter((image) => this.needsTagScan(image));
    if (pending.length === 0) return { scanned: 0, error: null };
    this._tagScanStop = false;
    this.tagScan = { done: 0, total: pending.length };
    let scanned = 0;
    let failures = 0;
    let error: string | null = null;
    let unsaved: Record<string, string> = {};
    const flush = async () => {
      const batch = unsaved;
      unsaved = {};
      if (Object.keys(batch).length > 0) await saveGalleryTags(batch);
    };
    try {
      for (const image of pending) {
        if (this._tagScanStop) break;
        const key = image.gallery_filename!;
        try {
          const tags = tagsFromInterrogation(await interrogateGalleryImage(key));
          this.detectedTags = { ...this.detectedTags, [key]: tags };
          unsaved[key] = tags;
          scanned++;
          failures = 0;
          if (scanned % 20 === 0) await flush();
        } catch (e) {
          error = e instanceof Error ? e.message : String(e);
          // One unreadable file is skipped; a tagger that cannot run at all ends the scan.
          if (++failures >= 3) break;
        }
        this.tagScan = { done: this.tagScan!.done + 1, total: pending.length };
      }
    } finally {
      await flush();
      this.tagScan = null;
    }
    return { scanned, error: failures >= 3 || scanned === 0 ? error : null };
  }

  stopTagScan() {
    this._tagScanStop = true;
  }

  /**
   * True once a background pass has matched every loaded image against the
   * saved characters, so counting them is a cache read rather than a freeze.
   */
  charactersWarm = $state(false);
  private _warmRun = 0;

  /** Match the loaded images in small slices between frames. A newer call replaces an older one. */
  async warmCharacters(): Promise<void> {
    const run = ++this._warmRun;
    this.charactersWarm = false;
    const images = [...this.images];
    for (let i = 0; i < images.length; i += 200) {
      if (run !== this._warmRun) return;
      for (const image of images.slice(i, i + 200)) this.charactersIn(image);
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    if (run === this._warmRun) this.charactersWarm = true;
  }

  /** How many loaded images each saved character was found in. */
  get characterCounts(): Record<string, number> {
    const counts: Record<string, number> = {};
    if (this.knownCharacters.length === 0) return counts;
    for (const image of this.images) {
      for (const name of this.charactersIn(image)) counts[name] = (counts[name] ?? 0) + 1;
    }
    return counts;
  }

  /**
   * File `images` into a board named after the character found in each. Only
   * Unsorted images move, and only when exactly one character was found, so a
   * board the user chose and a shared picture are both left alone.
   */
  sortByCharacter(images: OutputImage[]): { sorted: number; boards: string[] } {
    const next = { ...this.boardAssignments };
    const boards = new Set<string>();
    let sorted = 0;
    for (const image of images) {
      const key = this._assignmentKey(image);
      if (next[key] && next[key] !== "Unsorted") continue;
      const names = this.charactersIn(image);
      if (names.length !== 1) continue;
      const board = names[0]!.trim();
      if (!board || board === "Unsorted") continue;
      next[key] = board;
      boards.add(board);
      sorted++;
    }
    if (sorted > 0) {
      for (const board of boards) this.addBoard(board);
      this.boardAssignments = next;
      this.saveBoardAssignments();
    }
    return { sorted, boards: [...boards] };
  }

  // ---------------------------------------------------------------------------
  // Artist tag detection
  // ---------------------------------------------------------------------------

  private _artistIndexPromise: Promise<void> | null = null;

  /** Fetch and cache the artist search index from the given manifest URL. */
  async loadArtistIndex(manifestUrl: string): Promise<void> {
    if (this.artistIndexReady) return;
    if (this._artistIndexPromise) return this._artistIndexPromise;
    this._artistIndexPromise = (async () => {
      try {
        const client = createArtistGalleryClient({ manifestUrl, fetchImpl: cdnFetch });
        const hits = await client.loadSearchIndex();
        this.artistTagIndex = buildArtistTagIndex(hits);
        this.artistIndexReady = true;
        console.debug(`[artist] Index loaded: ${hits.length} entries, map size=${this.artistTagIndex.size}`);
      } catch (e) {
        console.error("Failed to load artist tag index:", e);
        this._artistIndexPromise = null;
      }
    })();
    return this._artistIndexPromise;
  }

  /** Detect artist tags present in an image's positive prompt. */
  detectedArtists(image: OutputImage): ArtistSearchHit[] {
    if (!this.artistIndexReady || this.artistTagIndex.size === 0) {
      console.debug(`[artist] detectedArtists: index not ready (ready=${this.artistIndexReady}, size=${this.artistTagIndex.size})`);
      return [];
    }
    const prompt = image.metadata?.positive_prompt;
    if (!prompt) {
      console.debug(`[artist] detectedArtists: no prompt for ${image.gallery_filename} (metadata=${JSON.stringify(image.metadata)})`);
      return [];
    }
    const hits = detectArtistsInPrompt(prompt, this.artistTagIndex);
    console.debug(`[artist] detectedArtists for ${image.gallery_filename}: prompt snippet="${prompt.slice(0, 80)}", hits=${hits.map(h => h.slug).join(",") || "none"}`);
    return hits;
  }

  /** The primary (first-ranked) artist tag detected in an image, or null. */
  primaryArtist(image: OutputImage): ArtistSearchHit | null {
    const hits = this.detectedArtists(image);
    return hits[0] ?? null;
  }

  /**
   * Scan every gallery image and assign it to a board named `@artist` based
   * on the primary detected artist tag.  Images with no detectable artist
   * tag are left untouched (existing board assignments preserved).  Returns
   * a summary of how many images were sorted.
   */
  async autoSortByArtist(
    manifestUrl: string,
    options: { overwriteExisting?: boolean } = {},
  ): Promise<{ sorted: number; scanned: number; boards: string[] }> {
    this.autoSorting = true;
    try {
      await this.loadArtistIndex(manifestUrl);
      if (!this.artistIndexReady) {
        this.showToast(locale.t("gallery.artist_index_unavailable"), "error");
        return { sorted: 0, scanned: 0, boards: [] };
      }
      // Make sure every image has its metadata loaded before scanning so we
      // don't miss images whose prompts haven't been hydrated yet.
      await this.hydrateMetadataInBackground();
      const overwrite = options.overwriteExisting ?? false;
      const newBoards = new Set<string>();
      const nextAssignments = { ...this.boardAssignments };
      let sorted = 0;
      let scanned = 0;
      for (const image of this.images) {
        scanned++;
        const key = this._assignmentKey(image);
        if (!overwrite) {
          const existing = this.boardAssignments[key];
          if (existing && existing !== "Unsorted") continue;
        }
        const primary = this.primaryArtist(image);
        if (!primary) continue;
        const boardName = artistBoardName(primary.slug);
        nextAssignments[key] = boardName;
        newBoards.add(boardName);
        sorted++;
      }
      if (newBoards.size > 0) {
        const merged = new Set<string>(this.customBoards);
        for (const b of newBoards) merged.add(b);
        this.customBoards = [...merged].sort((a, b) =>
          a.localeCompare(b, undefined, { sensitivity: "base" }),
        );
        this.saveCustomBoards();
      }
      this.boardAssignments = nextAssignments;
      this.saveBoardAssignments();
      return { sorted, scanned, boards: [...newBoards] };
    } finally {
      this.autoSorting = false;
    }
  }

  /**
   * Prepend a run's images to the gallery and the session list, returning the
   * objects the store now holds. `$state` gives each array its own proxy of a
   * plain object, and a proxy snapshots a field on first read, so a later
   * write to the plain object never reaches it. Both lists share one proxy
   * here, and callers make later writes (gallery_filename, metadata) through
   * the returned objects; otherwise deleting from the gallery misses the file.
   */
  addImages(newImages: OutputImage[]): OutputImage[] {
    this.images = [...newImages, ...this.images];
    const added = this.images.slice(0, newImages.length);
    this.sessionImages = [...added, ...this.sessionImages];
    return added;
  }

  /** Remember that `promptId` was a variations run, so its images grid together. */
  markVariationBatch(promptId: string) {
    if (!promptId || this.variationBatchIds.includes(promptId)) return;
    this.variationBatchIds = [...this.variationBatchIds, promptId].slice(
      -VARIATION_BATCH_MEMORY,
    );
  }

  /** Ask for `promptId`'s result to take over the lightbox when it lands. */
  markLightboxFollow(promptId: string) {
    if (!promptId || this.lightboxFollowIds.includes(promptId)) return;
    console.log("[lightbox] follow marked for", promptId);
    this.lightboxFollowIds = [...this.lightboxFollowIds, promptId].slice(
      -VARIATION_BATCH_MEMORY,
    );
  }

  /**
   * Whether `promptId` was marked, clearing the mark either way.
   *
   * Consumed rather than read so a re-delivery of the same run (a recovery
   * pass, a reconnect) does not yank the lightbox a second time off a mark
   * that was already acted on.
   */
  takeLightboxFollow(promptId: string): boolean {
    if (!promptId || !this.lightboxFollowIds.includes(promptId)) return false;
    this.lightboxFollowIds = this.lightboxFollowIds.filter((id) => id !== promptId);
    return true;
  }

  /**
   * The images from `image`'s own run, in the order they came back.
   *
   * addImages() prepends a run's images as one block, so a filter over
   * sessionImages preserves the order the backend returned them in -- which is
   * the order the grid has to show, since nothing else identifies which
   * variation is which.
   */
  batchFor(image: OutputImage | null): OutputImage[] {
    if (!image || !image.prompt_id) return [];
    const inSession = this.sessionImages.filter((i) => i.prompt_id === image.prompt_id);
    const list =
      inSession.length > 0
        ? inSession
        : this.images.filter((i) => i.prompt_id === image.prompt_id);
    if (isMingLayerImage(image) && list.length > 1) {
      return [...list].sort((a, b) => layerOrderValue(a) - layerOrderValue(b));
    }
    return list;
  }

  /** Whether `image` came from a variations run or a multi-layer Ming-Image Layer run. */
  batchGridAvailable(image: OutputImage | null): boolean {
    if (!image || !image.prompt_id) return false;
    if (!this.variationBatchIds.includes(image.prompt_id) && !isMingLayerImage(image)) {
      return false;
    }
    return this.batchFor(image).length > 1;
  }

  /** The open image's own run.  Empty unless the lightbox is on a batch. */
  get lightboxBatch(): OutputImage[] {
    return this.batchFor(this.selectedImage);
  }

  /** Whether the grid/single toggle has anything to toggle. */
  get lightboxHasBatchGrid(): boolean {
    return this.batchGridAvailable(this.selectedImage);
  }

  /**
   * Open the lightbox on one image.
   *
   * `grid` overrides the default choice, which is "grid if this image came from
   * a variations run".  The grid's own tiles pass it explicitly: selecting a
   * tile stays in the grid, and expanding one leaves it.
   */
  async openLightbox(image: OutputImage, grid?: boolean) {
    const token = ++this._lightboxToken;
    this.selectedImage = image;
    this.lastSelectedImage = image;
    this.lightboxOpen = true;
    this.lightboxGrid = grid ?? this.batchGridAvailable(image);
    const isJxl = image.gallery_filename?.endsWith(".jxl") ?? false;
    // Videos always play from the streaming URL. Never blob-ify an mp4: a 15 s
    // H3 clip can be hundreds of MB, and <video> needs Range requests to seek.
    if (isVideoImage(image)) {
      const videoFilename = await this.resolveGalleryFilename(image);
      if (token !== this._lightboxToken) return;
      if (videoFilename) {
        const url = await fullImageUrl(videoFilename);
        if (token !== this._lightboxToken) return;
        this.setLightboxUrl(url);
        this.lightboxLoading = false;
        return;
      }
    }
    if (image.fullImageUrl && !isJxl) {
      // Serve the real image from backend — supports right-click → Save with metadata.
      // JXL is excluded: WebView2 cannot decode JXL natively, so we always use the
      // blob URL (WebP) for display.
      this.setLightboxUrl(image.fullImageUrl);
      this.lightboxLoading = false;
    } else if (image.url) {
      // Session images still have a blob URL — show it immediately.
      // For JXL we keep the WebP blob URL permanently (no upgrade to gallery://
      // URL since WebView2 can't display JXL). For PNG we upgrade to the
      // gallery:// URL once persistence completes — but only if the resolved
      // filename is NOT a JXL file (guard against the race where gallery_filename
      // wasn't set yet when isJxl was computed above).
      this.setLightboxUrl(image.url);
      this.lightboxLoading = false;
      if (!isJxl) {
        const key = this._imageKey(image);
        const pending = this._persistPromises.get(key);
        if (pending) {
          const galleryFilename = await pending;
          if (galleryFilename && token === this._lightboxToken && this.lightboxOpen && this.selectedImage && this._imageKey(this.selectedImage) === key) {
            if (galleryFilename.endsWith(".jxl")) {
              // Persist completed and it turned out to be JXL — don't upgrade to
              // gallery:// (raw JXL, WebView2 can't decode). The WebP blob URL in
              // image.url is already correct.
            } else {
              const url = await fullImageUrl(galleryFilename);
              if (token === this._lightboxToken) this.setLightboxUrl(url);
            }
          }
        }
      }
    } else if (image.gallery_filename) {
      // Persisted images without a blob URL — load full-res from disk.
      // JXL files are transcoded to WebP on the fly by loadFullImage.
      this.setLightboxUrl(null);
      this.lightboxLoading = true;
      try {
        const fullUrl = await this.loadFullImage(image.gallery_filename);
        const owned = fullUrl.startsWith("blob:");
        if (token !== this._lightboxToken) {
          // Superseded while decoding: another image (or none) is selected now.
          if (owned) URL.revokeObjectURL(fullUrl);
          return;
        }
        this.setLightboxUrl(fullUrl, owned);
      } catch (e) {
        console.error("Failed to load full image:", e);
      } finally {
        if (token === this._lightboxToken) this.lightboxLoading = false;
      }
    }
  }

  /**
   * Point the lightbox at `url`, revoking the blob openLightbox decoded for the
   * previous image. `owned` marks a blob decoded here, which the next call (or
   * closeLightbox) then releases.
   */
  private setLightboxUrl(url: string | null, owned = false) {
    const previous = this._lightboxOwnedUrl;
    this._lightboxOwnedUrl = owned ? url : null;
    this.lightboxUrl = url;
    if (previous && previous !== url) URL.revokeObjectURL(previous);
  }

  /** Whether the open lightbox is showing a video rather than a still. */
  get lightboxIsVideo(): boolean {
    return this.selectedImage ? isVideoImage(this.selectedImage) : false;
  }

  /** Open lightbox with a raw image URL (e.g. preview blob). */
  openLightboxUrl(url: string) {
    this._lightboxToken++;
    this.selectedImage = null;
    this.setLightboxUrl(url);
    this.lightboxLoading = false;
    this.lightboxOpen = true;
    // A raw URL has no image behind it, so there is no run to grid.
    this.lightboxGrid = false;
    // If the URL belongs to a known session image, remember it so features
    // like "use as model thumbnail" can resolve a gallery file later (#232).
    const match = this.sessionImages.find((img) => img.url === url);
    if (match) this.lastSelectedImage = match;
  }

  /**
   * Resolve the persisted gallery filename for an image, waiting for an
   * in-flight persist if necessary. Returns null when the image was never
   * saved to the gallery (e.g. manual-save mode without saving).
   */
  async resolveGalleryFilename(image: OutputImage): Promise<string | null> {
    if (image.gallery_filename) return image.gallery_filename;
    const pending = this._persistPromises.get(this._imageKey(image));
    if (pending) {
      const galleryFilename = await pending;
      if (galleryFilename) return galleryFilename;
    }
    return image.gallery_filename ?? null;
  }

  /**
   * Insert an already-persisted gallery file (e.g. one saved from the Photopea
   * editor) at the top of the gallery. The backend's "image_saved" broadcast is
   * not consumed by the frontend, so newly written files must be surfaced here.
   */
  async addPersistedImage(
    galleryFilename: string,
    videoMeta?: { duration_seconds?: number; fps?: number; generationTimeMs?: number },
    addToSession = false,
  ) {
    // Mirror loadFromDisk's modern-format parse: {promptId}__{mode}__{origFilename}.
    let promptId = "";
    let origFilename = galleryFilename;
    let generationMode: GenerationMode | undefined;
    let isUpscaled = false;
    const modernParts = galleryFilename.split("__");
    if (modernParts.length >= 3) {
      promptId = modernParts[0] ?? "";
      generationMode = parseGenerationMode(modernParts[1] ?? "");
      origFilename = modernParts.slice(2).join("__");
      const lowered = origFilename.toLowerCase();
      isUpscaled = lowered.includes("upscale") || lowered.includes("upscaled");
    }

    const entry: OutputImage = {
      filename: origFilename,
      subfolder: "",
      type: "output",
      prompt_id: promptId,
      generation_mode: generationMode,
      is_upscaled: isUpscaled,
      thumbnailUrl: await thumbnailUrl(galleryFilename),
      fullImageUrl: await fullImageUrl(galleryFilename),
      gallery_filename: galleryFilename,
      generated_at_ms: Date.now(),
      duration_seconds: videoMeta?.duration_seconds,
      fps: videoMeta?.fps,
      generationTimeMs: videoMeta?.generationTimeMs,
    };
    this.images = [entry, ...this.images];
    // The "generated this session" tabs (e.g. BottomPanel's Videos tab) read
    // sessionImages, not images — videos land here instead of addImages()
    // because they're saved server-side rather than streamed as blobs, so
    // they need to be added to both to show up while the app is still open.
    if (addToSession) {
      // The gallery's proxy, not `entry`: see addImages().
      this.sessionImages = [this.images[0]!, ...this.sessionImages];
    }
    // Pull in the embedded metadata (artist detection etc.) in the background.
    void this.hydrateMetadataInBackground();
  }

  closeLightbox() {
    // Drop any load still in flight; the owned blob, if on screen, is revoked below.
    this._lightboxToken++;
    this._lightboxOwnedUrl = null;
    this.lightboxLoading = false;
    if (this.lightboxUrl?.startsWith("blob:")) {
      // Don't revoke a blob URL that is still referenced by a session image,
      // by progress.lastOutputImage, or by the open comparison viewer —
      // revoking would break subsequent lightbox opens, the post-generation
      // preview in PreviewImage, or a comparison side.
      const isShared =
        this.sessionImages.some((img) => img.url === this.lightboxUrl) ||
        progress.lastOutputImage === this.lightboxUrl ||
        progress.previewImage === this.lightboxUrl ||
        this.compareUrlA === this.lightboxUrl ||
        this.compareUrlB === this.lightboxUrl;
      if (!isShared) URL.revokeObjectURL(this.lightboxUrl);
    }
    this.lightboxOpen = false;
    this.lightboxGrid = false;
    this.selectedImage = null;
    this.lightboxUrl = null;
  }

  // ---------------------------------------------------------------------------
  // A/B comparison (issue #517)
  // ---------------------------------------------------------------------------

  /**
   * Resolve a displayable URL for an image, mirroring openLightbox's source
   * preference: the backend-served gallery file when it is browser-decodable,
   * the session blob URL otherwise, and an on-demand decode (JXL is transcoded
   * to WebP) for persisted files without a blob. `owned` marks URLs created
   * here — the only ones safe to revoke.
   */
  private async resolveCompareUrl(
    image: OutputImage,
  ): Promise<{ url: string | null; owned: boolean }> {
    const galleryFilename = await this.resolveGalleryFilename(image);
    const isJxl = galleryFilename?.endsWith(".jxl") ?? false;
    if (galleryFilename && !isJxl) {
      return { url: await fullImageUrl(galleryFilename), owned: false };
    }
    // Session images (and persisted JXL that already has a WebP blob) display
    // straight from the blob URL, which the session owns — never revoke it here.
    if (image.url) return { url: image.url, owned: false };
    if (galleryFilename) {
      try {
        return { url: await this.loadFullImage(galleryFilename), owned: true };
      } catch (e) {
        console.error("Failed to load full image for compare:", e);
        return { url: null, owned: false };
      }
    }
    return { url: image.fullImageUrl ?? null, owned: false };
  }

  private releaseCompareUrl(url: string | null) {
    if (!url || !this._compareOwnedUrls.has(url)) return;
    this._compareOwnedUrls.delete(url);
    if (url !== this.lightboxUrl) URL.revokeObjectURL(url);
  }

  /** Open the comparison viewer on two images. */
  async openCompare(a: OutputImage, b: OutputImage) {
    const token = ++this._compareToken;
    this.comparePin = null;
    this.releaseCompareUrl(this.compareUrlA);
    this.releaseCompareUrl(this.compareUrlB);
    this.compareUrlA = null;
    this.compareUrlB = null;
    this.compareA = a;
    this.compareB = b;
    this.compareOpen = true;
    this.compareLoading = true;
    try {
      const [resolvedA, resolvedB] = await Promise.all([
        this.resolveCompareUrl(a),
        this.resolveCompareUrl(b),
      ]);
      if (token !== this._compareToken) {
        // Superseded while resolving — drop anything we created.
        for (const r of [resolvedA, resolvedB]) {
          if (r.owned && r.url) URL.revokeObjectURL(r.url);
        }
        return;
      }
      if (resolvedA.owned && resolvedA.url) this._compareOwnedUrls.add(resolvedA.url);
      if (resolvedB.owned && resolvedB.url) this._compareOwnedUrls.add(resolvedB.url);
      this.compareUrlA = resolvedA.url;
      this.compareUrlB = resolvedB.url;
      if (!resolvedA.url || !resolvedB.url) {
        this.showToast(locale.t("gallery.compare.load_failed"), "error");
      }
    } finally {
      if (token === this._compareToken) this.compareLoading = false;
    }
  }

  /** Replace one side of the comparison, keeping the other in place. */
  async setCompareSide(side: "a" | "b", image: OutputImage) {
    if (!this.compareOpen) return;
    const token = ++this._compareToken;
    const previous = side === "a" ? this.compareUrlA : this.compareUrlB;
    if (side === "a") this.compareA = image;
    else this.compareB = image;
    this.compareLoading = true;
    try {
      const resolved = await this.resolveCompareUrl(image);
      if (token !== this._compareToken) {
        if (resolved.owned && resolved.url) URL.revokeObjectURL(resolved.url);
        return;
      }
      if (resolved.owned && resolved.url) this._compareOwnedUrls.add(resolved.url);
      this.releaseCompareUrl(previous);
      if (side === "a") this.compareUrlA = resolved.url;
      else this.compareUrlB = resolved.url;
      if (!resolved.url) this.showToast(locale.t("gallery.compare.load_failed"), "error");
    } finally {
      if (token === this._compareToken) this.compareLoading = false;
    }
  }

  /**
   * Images the comparison viewer can step through: persisted first, then
   * session-only ones. addImages() pushes the same object into both arrays,
   * so identity dedupe is enough.
   */
  private compareNavList(): OutputImage[] {
    const seen = new Set<OutputImage>();
    const list: OutputImage[] = [];
    for (const img of [...this.images, ...this.sessionImages]) {
      if (seen.has(img)) continue;
      seen.add(img);
      list.push(img);
    }
    return list;
  }

  /** Step one side of the comparison to the previous/next image (wraps). */
  async navigateCompare(side: "a" | "b", direction: "prev" | "next") {
    const list = this.compareNavList();
    if (list.length < 2) return;
    const current = side === "a" ? this.compareA : this.compareB;
    const index = current ? list.indexOf(current) : -1;
    if (index === -1) return;
    const nextIndex =
      direction === "next"
        ? (index + 1) % list.length
        : (index - 1 + list.length) % list.length;
    const next = list[nextIndex];
    if (next) await this.setCompareSide(side, next);
  }

  /** Swap which image is A and which is B (URLs move with them). */
  swapCompare() {
    const image = this.compareA;
    const url = this.compareUrlA;
    this.compareA = this.compareB;
    this.compareUrlA = this.compareUrlB;
    this.compareB = image;
    this.compareUrlB = url;
  }

  closeCompare() {
    this._compareToken++;
    this.releaseCompareUrl(this.compareUrlA);
    this.releaseCompareUrl(this.compareUrlB);
    this.compareOpen = false;
    this.compareLoading = false;
    this.compareA = null;
    this.compareB = null;
    this.compareUrlA = null;
    this.compareUrlB = null;
  }

  /**
   * One-button compare flow: the first image is pinned as side A, the second
   * opens the viewer. Re-clicking the pinned image cancels the pick.
   */
  toggleComparePin(image: OutputImage) {
    if (!this.comparePin) {
      this.comparePin = image;
      return;
    }
    if (this.comparePin === image) {
      this.comparePin = null;
      return;
    }
    void this.openCompare(this.comparePin, image);
  }

  cancelComparePin() {
    this.comparePin = null;
  }

  showToast(
    message: string,
    type: ToastType = "info",
    options: boolean | ToastOptions = false,
  ) {
    const toastOptions = typeof options === "boolean" ? { persistent: options } : options;
    this.toast = { message, type, ...toastOptions };
    if (this._toastTimer) clearTimeout(this._toastTimer);
    if (!toastOptions.persistent) {
      this._toastTimer = setTimeout(() => {
        this.toast = null;
        this._toastTimer = null;
      }, toastOptions.durationMs ?? 2000);
    } else {
      this._toastTimer = null;
    }
  }

  clearToast() {
    if (this._toastTimer) clearTimeout(this._toastTimer);
    this._toastTimer = null;
    this.toast = null;
  }

  /** Save generated images to the persistent gallery on disk.
   *  Skipped when manualSaveMode is on — user saves manually via saveImageToDir.
   *  If blobs are provided (from WebSocket delivery), use the bytes-based API
   *  to avoid a round-trip to ComfyUI's output directory.
   *  In browser mode, tempFilenames are used to save directly from server temp storage. */
  async persistImages(
    images: OutputImage[],
    metadata?: Record<string, string>,
    blobs?: Blob[],
    metadataMode?: string,
    tempFilenames?: (string | undefined)[],
    perImageMetadata?: Array<Record<string, string> | undefined>,
  ) {
    if (generation.manualSaveMode) return;

    // Create per-image persist promises up-front so copyToClipboard / openLightbox
    // can await them even if this loop hasn't reached the image yet.
    const resolvers: Array<(gf: string) => void> = [];
    for (const img of images) {
      let resolve!: (gf: string) => void;
      const promise = new Promise<string>((r) => { resolve = r; });
      this._persistPromises.set(this._imageKey(img), promise);
      resolvers.push(resolve);
    }

    for (let i = 0; i < images.length; i++) {
      const img = images[i]!;
      const imgMetadata = perImageMetadata?.[i] ?? metadata;
      try {
        let galleryFilename: string;
        const blob = blobs?.[i];
        const tempFilename = tempFilenames?.[i];
        // Prefer temp-file save when available — avoids serialising multi-MB
        // images as JSON number arrays through the IPC bridge.
        if (tempFilename) {
          try {
            galleryFilename = await saveToGalleryTemp(
              tempFilename,
              img.filename,
              img.prompt_id,
              img.generation_mode,
              imgMetadata,
              metadataMode,
              generation.invisibleWatermark,
            );
          } catch (tempError) {
            if (!blob) throw tempError;
            console.warn("[persistImages] temp save failed; falling back to in-memory blob:", tempError);
            const bytes = await blobToBytes(blob);
            galleryFilename = await saveToGalleryBytes(
              bytes,
              img.filename,
              img.prompt_id,
              img.generation_mode,
              imgMetadata,
              metadataMode,
              generation.invisibleWatermark,
            );
          }
        } else if (blob) {
          const bytes = await blobToBytes(blob);
          console.log("[persistImages] saveToGalleryBytes — filename:", img.filename, "blobType:", blob.type, "bytes:", bytes.length);
          galleryFilename = await saveToGalleryBytes(
            bytes,
            img.filename,
            img.prompt_id,
            img.generation_mode,
            imgMetadata,
            metadataMode,
            generation.invisibleWatermark,
          );
          console.log("[persistImages] saved → galleryFilename:", galleryFilename);
        } else {
          galleryFilename = await saveToGallery(
            img.filename,
            img.subfolder,
            img.prompt_id,
            img.generation_mode,
            imgMetadata,
            metadataMode,
            generation.invisibleWatermark,
          );
        }
        const sessionKey = this._assignmentKey(img);
        img.gallery_filename = galleryFilename;
        // A favourite or rating given while the save was in flight was stored
        // under the session key; keep it now the image has a gallery file.
        this._moveAssignments(sessionKey, galleryFilename);
        img.thumbnailUrl = await thumbnailUrl(galleryFilename);
        img.fullImageUrl = await fullImageUrl(galleryFilename);
        img.tempFilename = undefined;
        img.displayTempFilename = undefined;
        resolvers[i]!(galleryFilename);
      } catch (e) {
        console.error("Failed to save image to gallery:", e);
        resolvers[i]!("");
      } finally {
        this._persistPromises.delete(this._imageKey(img));
      }
    }
    // Trigger reactivity so components re-render with newly assigned thumbnailUrls
    this.sessionImages = [...this.sessionImages];
    // Refresh storage info after saving images
    if (isBrowserMode) {
      this.refreshStorageInfo();
    }
  }

  /** Record a server `image_saved` broadcast for a prompt. */
  noteSaved(promptId: string, galleryFilename: string) {
    if (!promptId || !galleryFilename) return;
    const files = this._savedByPrompt.get(promptId) ?? [];
    if (!files.includes(galleryFilename)) {
      this._savedByPrompt.set(promptId, [...files, galleryFilename]);
    }
    // Bounded: entries for prompts this page never finishes are dropped oldest first.
    while (this._savedByPrompt.size > 200) {
      const oldest = this._savedByPrompt.keys().next().value;
      if (oldest === undefined) break;
      this._savedByPrompt.delete(oldest);
    }
    const waiters = this._savedWaiters.get(promptId);
    if (waiters) {
      this._savedWaiters.delete(promptId);
      for (const wake of waiters) wake();
    }
  }

  /**
   * Gallery files another client already saved for this prompt, waiting up
   * to `timeoutMs` for its save to land. Returns null when nobody saved it,
   * so the caller should save it itself.
   */
  async waitForSavedElsewhere(promptId: string, timeoutMs: number): Promise<string[] | null> {
    if (!this._savedByPrompt.has(promptId)) {
      await new Promise<void>((resolve) => {
        const timer = setTimeout(done, timeoutMs);
        function done() {
          clearTimeout(timer);
          resolve();
        }
        this._savedWaiters.set(promptId, [...(this._savedWaiters.get(promptId) ?? []), done]);
      });
      this._savedWaiters.delete(promptId);
    }
    const files = this._savedByPrompt.get(promptId);
    this._savedByPrompt.delete(promptId);
    return files && files.length > 0 ? files : null;
  }

  /** Point session images at gallery files another client saved for them. */
  async adoptSavedImages(images: OutputImage[], galleryFilenames: string[]) {
    for (let i = 0; i < images.length; i++) {
      const img = images[i]!;
      const galleryFilename = galleryFilenames[i];
      if (!galleryFilename) continue;
      const sessionKey = this._assignmentKey(img);
      img.gallery_filename = galleryFilename;
      this._moveAssignments(sessionKey, galleryFilename);
      img.thumbnailUrl = await thumbnailUrl(galleryFilename);
      img.fullImageUrl = await fullImageUrl(galleryFilename);
      img.tempFilename = undefined;
      img.displayTempFilename = undefined;
    }
    this.sessionImages = [...this.sessionImages];
  }

  /** Serialize directory reads so an older listing cannot overwrite a newer one. */
  loadFromDisk(refreshMetadata = false): Promise<boolean> {
    const previous = this._diskLoadPromise ?? Promise.resolve(true);
    const pending = previous.then(() => this._loadFromDisk(refreshMetadata)).finally(() => {
      if (this._diskLoadPromise === pending) this._diskLoadPromise = null;
    });
    this._diskLoadPromise = pending;
    return pending;
  }

  async refresh() {
    if (this.refreshing || this.loading) return;
    this.refreshing = true;
    try {
      const success = await this.loadFromDisk(true);
      this.showToast(
        locale.t(success ? "gallery.toast.refreshed" : "gallery.toast.refresh_failed"),
        success ? "success" : "error",
      );
    } finally {
      this.refreshing = false;
    }
  }

  /** Reconcile saved files with live objects, preserving unsaved and in-flight results. */
  private async _loadFromDisk(refreshMetadata: boolean): Promise<boolean> {
    this.loading = true;
    try {
      // Finish older metadata reads before invalidating their results.
      await this._metadataHydrationPromise;
      const before = new Map(this.images.map(image => [image, image.gallery_filename]));
      const beforeNames = new Set(before.values());
      const entries = await listGalleryImageEntries();
      const diskNames = new Set(entries.map(entry => entry.filename));
      const revision = refreshMetadata ? Date.now() : undefined;
      const loaded: OutputImage[] = [];
      for (const entry of entries) {
        const filename = entry.filename;
        try {
          // New format: {promptId}__{mode}__{origFilename}; legacy: {promptId}_{origFilename}
          let promptId = "";
          let origFilename = filename;
          let generationMode: GenerationMode | undefined;
          let isUpscaled = false;
          const modernParts = filename.split("__");
          if (entry.linked_folder) {
            // A linked folder's file is named by an opaque token; show its own name.
            origFilename = entry.display_name ?? filename;
          } else if (modernParts.length >= 3) {
            promptId = modernParts[0] ?? "";
            generationMode = parseGenerationMode(modernParts[1] ?? "");
            origFilename = modernParts.slice(2).join("__");
            if (generationMode === "img2img") {
              const lowered = origFilename.toLowerCase();
              isUpscaled = lowered.includes("upscale") || lowered.includes("upscaled");
            }
          } else {
            const underscoreIdx = filename.indexOf("_");
            promptId = underscoreIdx > 0 ? filename.substring(0, underscoreIdx) : "";
            origFilename = underscoreIdx > 0 ? filename.substring(underscoreIdx + 1) : filename;
            const lowered = origFilename.toLowerCase();
            isUpscaled = lowered.includes("upscale") || lowered.includes("upscaled");
          }

          const thumb = await thumbnailUrl(filename);
          const full = await fullImageUrl(filename);
          const version = `${entry.modified_ms}-${entry.size_bytes}${revision ? `-${revision}` : ""}`;
          loaded.push({
            filename: origFilename,
            subfolder: "",
            type: "output",
            prompt_id: promptId,
            generation_mode: generationMode,
            is_upscaled: isUpscaled,
            url: undefined,
            thumbnailUrl: `${thumb}${thumb.includes("?") ? "&" : "?"}v=${version}`,
            fullImageUrl: `${full}${full.includes("?") ? "&" : "?"}v=${version}`,
            gallery_filename: filename,
            file_size_bytes: entry.size_bytes,
            generated_at_ms: entry.modified_ms,
            duration_seconds: entry.duration_seconds,
            fps: entry.fps,
            linked_folder: entry.linked_folder,
          });
        } catch (e) {
          console.error(`Failed to parse gallery entry ${filename}:`, e);
        }
      }
      // Resolve against the current arrays after all awaits: generation, saving,
      // and deletion can finish while the directory request is in flight.
      await this._metadataHydrationPromise;
      await Promise.all(this._persistPromises.values());
      const existing = new Map<string, OutputImage>();
      for (const image of [...this.sessionImages, ...this.images]) {
        if (image.gallery_filename && !existing.has(image.gallery_filename)) {
          existing.set(image.gallery_filename, image);
        }
      }
      const reconciled: OutputImage[] = [];
      for (const diskImage of loaded) {
        const name = diskImage.gallery_filename!;
        const image = existing.get(name);
        if (!image && beforeNames.has(name)) continue; // Deleted during the scan.
        if (!image && this._pendingDeleteNames.has(name)) continue; // Waiting out its undo window.
        if (image) {
          const changed = image.file_size_bytes !== diskImage.file_size_bytes
            || image.generated_at_ms !== diskImage.generated_at_ms;
          if (before.get(image) === name && (refreshMetadata || changed)) {
            image.metadata = undefined;
            this._metadataMisses.delete(name);
          }
          image.thumbnailUrl = diskImage.thumbnailUrl;
          image.fullImageUrl = diskImage.fullImageUrl;
          image.file_size_bytes = diskImage.file_size_bytes;
          image.generated_at_ms = diskImage.generated_at_ms;
          image.duration_seconds = diskImage.duration_seconds;
          image.fps = diskImage.fps;
        }
        reconciled.push(image ?? diskImage);
      }

      const loadedNames = new Set(loaded.map(image => image.gallery_filename));
      const retained = this.images.filter(image => !image.gallery_filename
        || !before.has(image)
        || before.get(image) !== image.gallery_filename
        || (diskNames.has(image.gallery_filename) && !loadedNames.has(image.gallery_filename)));
      const seen = new Set<string | OutputImage>();
      const next = [...retained, ...reconciled].filter(image => {
        const key = image.gallery_filename ?? image;
        if (seen.has(key)) return false;
        seen.add(key);
        return true;
      });
      const kept = new Set(next);
      const removed = this.images.filter(image => !kept.has(image));
      this.images = next;
      this.sessionImages = this.sessionImages.filter(image => kept.has(image));
      if (this.selectedImage && !kept.has(this.selectedImage)) this.closeLightbox();
      if (this.lastSelectedImage && !kept.has(this.lastSelectedImage)) this.lastSelectedImage = null;
      if (this.comparePin && !kept.has(this.comparePin)) this.comparePin = null;
      if ((this.compareA && !kept.has(this.compareA)) || (this.compareB && !kept.has(this.compareB))) {
        this.closeCompare();
      }
      const usedUrls = new Set([
        ...next.map(image => image.url), this.lightboxUrl, this.compareUrlA, this.compareUrlB,
        progress.lastOutputImage, progress.previewImage,
      ]);
      for (const image of removed) {
        if (image.url?.startsWith("blob:") && !usedUrls.has(image.url)) URL.revokeObjectURL(image.url);
      }
      if (refreshMetadata) this._metadataMisses.clear();
      if (isBrowserMode) void this.refreshStorageInfo();
      if (this.visualDuplicatesOnly) void this.loadVisualDuplicates();
      const hydration = this.hydrateMetadataInBackground();
      if (refreshMetadata) await hydration;
      return true;
    } catch (e) {
      console.error("Failed to list gallery images:", e);
      return false;
    } finally {
      this.loading = false;
    }
  }

  /** Null until hydration starts; resolves when ALL pending images have metadata. */
  private _metadataHydrationPromise: Promise<void> | null = null;

  /**
   * Gallery filenames that returned no metadata. Without this, anything the
   * backend can't find metadata for stays in `pending` forever and is re-read
   * in full on every gallery load — cheap for a stray PNG, expensive for a
   * multi-megabyte clip saved before videos carried metadata at all.
   * Session-scoped: metadata is written at save time, so a file that has none
   * now will not grow any while the app is running.
   */
  private _metadataMisses = new Set<string>();

  /**
   * Walk the gallery and lazily read embedded metadata for any entry that
   * doesn't have it yet.  Runs in small batches with yields so the UI stays
   * smooth. Safe to call more than once — the second caller awaits the first run.
   */
  async hydrateMetadataInBackground(): Promise<void> {
    if (this._metadataHydrationPromise) return this._metadataHydrationPromise;
    // Reset on completion so images added after this run can be hydrated by a
    // later call. Without the reset the memoized promise stays resolved forever
    // and newly inserted images never get their metadata.
    this.hydratingMetadata = true;
    this._metadataHydrationPromise = this._runMetadataHydration().finally(() => {
      this._metadataHydrationPromise = null;
      this.hydratingMetadata = false;
    });
    return this._metadataHydrationPromise;
  }

  private async _runMetadataHydration(): Promise<void> {
    // Capture object references (not indices) so that later insertions into
    // this.images cannot cause us to skip or mis-target images.
    const pending = this.images.filter(
      (img) =>
        img && !img.metadata && img.gallery_filename && !this._metadataMisses.has(img.gallery_filename),
    );
    // Videos go last and in smaller batches: the backend reads the whole file
    // to find the metadata box, so a batch of clips moves far more bytes than
    // a batch of stills. Images first means artist badges appear promptly
    // instead of queueing behind the expensive reads.
    const stills = pending.filter((img) => !isVideoImage(img));
    const videos = pending.filter((img) => isVideoImage(img));
    console.debug(
      `[artist] Hydrating metadata for ${stills.length} images + ${videos.length} videos / ${this.images.length} entries`,
    );
    const hydrated = (await this._hydrateBatched(stills, 12)) + (await this._hydrateBatched(videos, 3));
    console.debug(`[artist] Hydration complete: ${hydrated} entries loaded`);
  }

  /** Read metadata for `pending` in slices of `batch`, yielding between them. Returns the hydrated count. */
  private async _hydrateBatched(pending: OutputImage[], batch: number): Promise<number> {
    let hydrated = 0;
    for (let b = 0; b < pending.length; b += batch) {
      const slice = pending.slice(b, b + batch);
      await Promise.all(
        slice.map(async (img) => {
          if (!img || img.metadata || !img.gallery_filename) return;
          try {
            const meta = await readImageMetadata(img.gallery_filename);
            if (!meta) {
              console.debug(`[artist] readImageMetadata returned null for ${img.gallery_filename}`);
              this._metadataMisses.add(img.gallery_filename);
              return;
            }
            if (!img.metadata) {
              // Direct property mutation — same pattern as App.svelte's lightbox
              // load path; Svelte 5's deep proxy tracks this correctly.
              img.metadata = meta;
              hydrated++;
            }
          } catch (e) {
            // Non-fatal — just means this entry won't get artist badges.
            console.debug("[artist] Metadata hydration failed for", img.gallery_filename, e);
            this._metadataMisses.add(img.gallery_filename);
          }
        }),
      );
      // Yield to keep the UI responsive between batches
      await new Promise((r) => setTimeout(r, 0));
    }
    return hydrated;
  }

  /** Load full-resolution image data on demand. Returns the blob URL. */
  async loadFullImage(galleryFilename: string): Promise<string> {
    // mp4: hand back the streaming URL. Decoding into a blob would defeat
    // Range requests and pull the whole clip into memory.
    if (galleryFilename.toLowerCase().endsWith(".mp4")) {
      return fullImageUrl(galleryFilename);
    }
    // Use the display variant: JXL files are transcoded to WebP server-side
    // since WebView2 cannot natively decode JXL in <img> tags.
    const bytes = await loadGalleryImageDisplay(galleryFilename);
    const ext = galleryFilename.split(".").pop()?.toLowerCase() ?? "png";
    const mimeType =
      ext === "jxl"
        ? "image/webp"  // JXL was transcoded to WebP by loadGalleryImageDisplay
        : ext === "jpg" || ext === "jpeg"
          ? "image/jpeg"
          : ext === "webp"
            ? "image/webp"
            : "image/png";
    const blob = new Blob([new Uint8Array(bytes)], { type: mimeType });
    return URL.createObjectURL(blob);
  }

  /**
   * Resolve an image's pixels to PNG bytes from whichever source is available:
   * a persisted gallery file, the in-memory session blob, a browser-mode temp
   * file, an object URL, or the ComfyUI output endpoint. Lets just-generated
   * (not-yet-persisted) session images be saved/copied/interrogated without a
   * 404 round-trip to ComfyUI for a filename that only exists in the gallery DB.
   */
  async resolveImagePngBytes(image: OutputImage): Promise<number[]> {
    let bytes: number[] | null = null;
    const isJxlGallery = image.gallery_filename?.endsWith(".jxl") ?? false;
    if (image.gallery_filename) {
      // JXL and WebP are transcoded server-side to PNG — universally compatible,
      // and the Rust path re-embeds the metadata losslessly instead of round-tripping
      // the pixels through a canvas (which would destroy stealth-alpha bits).
      bytes =
        isJxlGallery || isWebpGalleryFile(image.gallery_filename)
          ? await loadGalleryImagePng(image.gallery_filename)
          : await loadGalleryImage(image.gallery_filename);
    } else if (image.sessionBlob && image.sessionBlob.type !== "image/jxl") {
      bytes = await this._blobToPngBytes(image.sessionBlob);
    } else if (isBrowserMode && (image.displayTempFilename || image.tempFilename)) {
      // Browser-mode JXL needs the pre-built display copy. If the temp file
      // has expired, fall back to the session blob/display URL already held by the client.
      const fetchFilename = image.displayTempFilename ?? image.tempFilename!;
      try {
        bytes = await this._tempImageToPngBytes(fetchFilename, fetchFilename);
      } catch (tempError) {
        console.warn("Temp image fetch failed; falling back to session image:", tempError);
        if (image.url) {
          bytes = await this._fetchUrlToPngBytes(image.url);
        } else if (image.sessionBlob) {
          bytes = await this._blobToPngBytes(image.sessionBlob);
        } else {
          throw tempError;
        }
      }
    } else if (image.url) {
      bytes = await this._fetchUrlToPngBytes(image.url);
    } else {
      bytes = await getOutputImage(image.filename, image.subfolder);
    }
    if (!bytes) throw new Error(locale.t("gallery.error.image_bytes_unavailable"));
    return this._ensurePngBytes(bytes);
  }

  /**
   * Raw WebP bytes for an image whose canonical form is WebP, or `null` when it
   * is not a WebP image. WebP is exported natively rather than transcoded: it is
   * universally readable, and re-encoding would strip the stealth-alpha bits.
   */
  private async _resolveWebpBytes(image: OutputImage): Promise<number[] | null> {
    if (image.gallery_filename && isWebpGalleryFile(image.gallery_filename)) {
      // `loadGalleryImageDisplay` returns WebP files verbatim (no transcode).
      return await loadGalleryImageDisplay(image.gallery_filename);
    }
    if (image.sessionBlob?.type === "image/webp") {
      return await blobToBytes(image.sessionBlob);
    }
    return null;
  }

  /** Save an image to a user-chosen location via native file dialog (or browser download). */
  async saveImageAs(image: OutputImage) {
    if (isVideoImage(image)) {
      await this.saveVideoAs(image);
      return;
    }
    if (this.saving) return;
    this.saving = true;
    try {
      const webpBytes = await this._resolveWebpBytes(image);
      let bytes = webpBytes ?? (await this.resolveImagePngBytes(image));
      const isWebp = webpBytes !== null;
      if (image.metadata) {
        try {
          bytes = await embedImageMetadataBytes(bytes, image.metadata, generation.metadataMode);
        } catch (e) {
          console.warn("Failed to embed metadata into export:", e);
        }
      }

      const defaultFilename = isWebp
        ? webpNormalizedFilename(image.filename)
        : pngNormalizedFilename(image.filename);
      const path = await showSaveDialog(
        defaultFilename,
        isWebp ? WEBP_SAVE_EXTENSIONS : PNG_SAVE_EXTENSIONS
      );
      if (path) {
        await saveImageFile(bytes, path);
      } else {
        triggerBrowserDownload(
          new Uint8Array(bytes),
          defaultFilename,
          isWebp ? "image/webp" : "image/png"
        );
      }
      this.showToast(locale.t("gallery.toast.image_saved"), "success");
    } catch (e) {
      console.error("Failed to save image:", e);
    } finally {
      this.saving = false;
    }
  }

  /**
   * Save a gallery video to a user-chosen location.
   *
   * Video bytes are never marshalled through IPC: Tauri v2 serializes
   * `Vec<u8>` as a JSON number array, so a few hundred MB of mp4 would balloon
   * into gigabytes of JSON. On desktop Rust copies the file; in browser mode
   * the anchor downloads straight from the streaming endpoint, so the bytes
   * never pass through JS either.
   */
  async saveVideoAs(image: OutputImage) {
    if (this.saving) return;
    this.saving = true;
    try {
      const videoFilename = await this.resolveGalleryFilename(image);
      if (!videoFilename) {
        this.showToast(locale.t("gallery.toast.not_saved_yet"), "error");
        return;
      }
      if (isTauri) {
        const { save } = await import("@tauri-apps/plugin-dialog");
        const path = await save({
          defaultPath: videoFilename,
          filters: [{ name: "Videos", extensions: MP4_SAVE_EXTENSIONS }],
        });
        if (!path) return;
        await copyGalleryFileTo(videoFilename, path);
      } else {
        const url = await fullImageUrl(videoFilename);
        const a = document.createElement("a");
        a.href = url;
        a.download = videoFilename;
        document.body.appendChild(a);
        a.click();
        document.body.removeChild(a);
      }
      this.showToast(locale.t("gallery.toast.video_saved"), "success");
    } catch (e) {
      console.error("Failed to save video:", e);
      this.showToast(locale.t("gallery.toast.failed_save_video"), "error");
    } finally {
      this.saving = false;
    }
  }

  /** Save a blob URL image to a user-chosen location (or browser download). */
  async saveBlobAs(blobUrl: string, defaultName: string = "image.png") {
    if (this.saving) return;
    this.saving = true;
    try {
      let saveBytes: number[];
      let blob: Blob | null = null;
      try {
        const response = await fetch(blobUrl);
        if (!response.ok) throw new Error(`Failed to fetch image: ${response.status}`);
        blob = await response.blob();
      } catch {
        blob = null;
      }

      if (!blob && blobUrl.startsWith("blob:")) {
        saveBytes = await this._blobUrlToPngBytes(blobUrl);
      } else if (blob) {
        saveBytes = await this._blobToPngBytes(blob);
      } else {
        throw new Error(locale.t("gallery.error.image_url_unavailable"));
      }

      // Normalise the default filename extension — always saving as PNG.
      const pngName = pngNormalizedFilename(defaultName);
      const path = await showSaveDialog(pngName, PNG_SAVE_EXTENSIONS);
      if (path) {
        await saveImageFile(saveBytes, path);
      } else {
        triggerBrowserDownload(new Uint8Array(saveBytes), pngName, "image/png");
      }
      this.showToast(locale.t("gallery.toast.image_saved"), "success");
    } catch (e) {
      console.error("Failed to save image:", e);
    } finally {
      this.saving = false;
    }
  }

  /**
   * Write one image (or copy one video) into `dir`, metadata embedded. `used`
   * holds the lower-cased names already written in this batch; a clash gets a
   * numbered suffix instead of overwriting the earlier file.
   */
  private async _writeToDir(image: OutputImage, dir: string, used?: Set<string>): Promise<void> {
    const unique = (name: string): string => {
      if (!used) return name;
      const dot = name.lastIndexOf(".");
      const stem = dot > 0 ? name.slice(0, dot) : name;
      const ext = dot > 0 ? name.slice(dot) : "";
      let candidate = name;
      for (let n = 2; used.has(candidate.toLowerCase()); n++) candidate = `${stem}_${n}${ext}`;
      used.add(candidate.toLowerCase());
      return candidate;
    };
    if (isVideoImage(image)) {
      const videoFilename = await this.resolveGalleryFilename(image);
      if (!videoFilename) throw new Error("video is not saved to the gallery yet");
      await copyGalleryFileTo(videoFilename, `${dir}/${unique(image.filename || videoFilename)}`);
      return;
    }
    const webpBytes = await this._resolveWebpBytes(image);
    let bytes = webpBytes ?? (await this.resolveImagePngBytes(image));
    const rawName = image.filename || `image_${Date.now()}.png`;
    const filename =
      webpBytes !== null ? webpNormalizedFilename(rawName) : pngNormalizedFilename(rawName);
    if (image.metadata) {
      bytes = await embedImageMetadataBytes(bytes, image.metadata, generation.metadataMode);
    }
    await saveImageFile(bytes, `${dir}/${unique(filename)}`);
  }

  /** Save copies of several images into one folder. Returns how many were written. */
  async exportImagesToDir(
    images: OutputImage[],
    dir: string,
    onProgress?: (done: number, total: number) => void,
  ): Promise<number> {
    const used = new Set<string>();
    let saved = 0;
    let done = 0;
    for (const image of images) {
      try {
        await this._writeToDir(image, dir, used);
        saved++;
      } catch (e) {
        console.error("Failed to export image:", e);
      }
      onProgress?.(++done, images.length);
    }
    return saved;
  }

  /** Save an image directly to a specific directory (manual save mode). Embeds metadata. */
  async saveImageToDir(image: OutputImage, dir: string) {
    try {
      await this._writeToDir(image, dir);
      this.showToast(locale.t("gallery.toast.image_saved"), "success");
    } catch (e) {
      console.error("Failed to save image to directory:", e);
      this.showToast(locale.t("gallery.toast.failed_save"), "error");
    }
  }

  /** Copy a gallery image file to clipboard (as file reference). */
  async copyToClipboard(image: OutputImage) {
    if (isVideoImage(image)) {
      await this.copyVideoToClipboard(image);
      return;
    }
    this.showToast(locale.t("gallery.toast.copying"), "info", true);
    try {
      if (isBrowserMode) {
        // Browser mode: prefer gallery file (has metadata embedded).
        // If persist hasn't finished yet, wait for it (shows "Copying…" meanwhile).
        let galleryFilename = image.gallery_filename;
        if (!galleryFilename) {
          const key = this._imageKey(image);
          const pending = this._persistPromises.get(key);
          if (pending) {
            galleryFilename = await pending;
          }
        }
        // Step 1: Try server-side native clipboard (preserves full PNG with metadata).
        // May fail on headless servers without xclip/wl-copy — fall through to browser API.
        if (galleryFilename) {
          // JXL: the server-side clipboard handler can't paste raw JXL as an
          // image, and the standard fetch path serves WebP (no metadata).
          // Explicitly transcode to PNG + re-embed metadata so paste targets
          // get a usable, metadata-bearing image.
          if (galleryFilename.endsWith(".jxl")) {
            let pngBytes: number[] | null = null;
            try {
              pngBytes = await loadGalleryImagePng(galleryFilename);
            } catch (e) {
              console.warn("JXL gallery transcode failed, falling back to display copy:", e);
              const displayUrl = image.displayTempFilename
                ? tempImageUrl(image.displayTempFilename)
                : (image.url || (this.selectedImage === image ? this.lightboxUrl : null));
              if (displayUrl) {
                try {
                  pngBytes = await this._blobUrlToPngBytes(displayUrl);
                } catch (e2) {
                  console.warn("JXL display copy fallback also failed:", e2);
                }
              }
            }
            if (pngBytes) {
              if (image.metadata) {
                try {
                  pngBytes = await embedImageMetadataBytes(pngBytes, image.metadata, generation.metadataMode);
                } catch (e) {
                  console.warn("Failed to embed PNG metadata into JXL clipboard copy:", e);
                }
              }
              await this.writeBlobToClipboard(pngBlobFromBytes(pngBytes));
              this.showToast(locale.t("gallery.toast.copied"), "success");
              return;
            }
          }
          // The server only lets a client on its own machine use its
          // clipboard, so a remote LAN client skips straight to the browser
          // API instead of uploading the image just to be refused. The bytes
          // come from the gallery URL: browser clients never get host paths.
          if (pageIsOnServerHost()) {
            try {
              const resp = await fetch(await fullImageUrl(galleryFilename));
              if (resp.ok) {
                const bytes = Array.from(new Uint8Array(await resp.arrayBuffer()));
                const ext = galleryFilename.slice(galleryFilename.lastIndexOf(".") + 1).toLowerCase();
                await copyBytesToClipboard(bytes, ext);
                this.showToast(locale.t("gallery.toast.copied"), "success");
                return;
              }
            } catch {
              // Server-side clipboard unavailable — fall through to browser API
            }
          }
        }
        // Step 2: Try browser Clipboard API, with server-side fallback for insecure (HTTP) contexts.
        // Prefer the server-served gallery URL over blob URLs (blob: URLs fail through Cloudflare proxy).
        let fetchUrl = image.fullImageUrl;
        if (!fetchUrl && galleryFilename) {
          fetchUrl = await fullImageUrl(galleryFilename);
        }
        if (!fetchUrl)
          fetchUrl = (image.url || (this.selectedImage === image ? this.lightboxUrl : null)) ?? undefined;
        if (fetchUrl) {
          try {
            const resp = await fetch(fetchUrl);
            if (!resp.ok) {
              this.showToast(locale.t("gallery.toast.copy_failed"), "error");
              return;
            }
            const blob = await resp.blob();
            const pngBlob = blob.type.startsWith("image/") ? blob : new Blob([blob], { type: "image/png" });
            await this.writeBlobToClipboard(pngBlob);
            this.showToast(locale.t("gallery.toast.copied"), "success");
            return;
          } catch {
            // fetch on blob: URLs can be blocked by CSP (e.g. Cloudflare proxy).
            // Fall back to <img> + canvas approach for blob URLs.
            if (fetchUrl.startsWith("blob:")) {
              try {
                const bytes = await this._blobUrlToPngBytes(fetchUrl);
                const pngBlob = new Blob([new Uint8Array(bytes)], { type: "image/png" });
                await this.writeBlobToClipboard(pngBlob);
                this.showToast(locale.t("gallery.toast.copied"), "success");
                return;
              } catch {
                // Canvas fallback also failed — fall through
              }
            }
          }
        }
        // Step 3: Image genuinely not available yet (no URL or gallery file).
        this.showToast(locale.t("gallery.toast.not_saved_yet"), "info");
        return;
      }
      // Tauri mode: prefer native clipboard.
      // Wait for a still-running persist first: the gallery file goes on the
      // clipboard as a file reference (byte-for-byte, NovelAI chunks intact),
      // while the blob fallback below may have to re-encode the pixels.
      const desktopGalleryFilename = await this.resolveGalleryFilename(image);
      if (desktopGalleryFilename) {
        if (desktopGalleryFilename.endsWith(".jxl")) {
          // JXL can't be pasted as an image from the raw file path — the
          // backend transcodes to PNG (with metadata embedded) and puts it on
          // the clipboard in one call, so no image bytes cross IPC.
          await copyGalleryImageToClipboard(
            desktopGalleryFilename,
            image.metadata ?? undefined,
            generation.metadataMode,
          );
        } else {
          const path = await getGalleryImagePath(desktopGalleryFilename);
          await copyImageToClipboard(path);
        }
      } else if (image.url || image.sessionBlob) {
        await this.copyBlobToClipboard(
          image.url ?? "",
          image.metadata ?? undefined,
          image.sessionBlob,
        );
        return;
      } else {
        this.showToast(locale.t("gallery.toast.not_saved_yet"), "info");
        return;
      }
      this.showToast(locale.t("gallery.toast.copied"), "success");
    } catch (e) {
      console.error("Failed to copy to clipboard:", e);
      this.showToast(locale.t("gallery.toast.failed_copy"), "error");
    }
  }

  /**
   * Copy a gallery video to the clipboard as a file reference.
   *
   * Nothing here decodes or re-encodes: an mp4 goes on the clipboard the same
   * way a file manager puts one there, so pasting into a chat client or a
   * folder yields the original file, audio included.
   *
   * Browser mode has no equivalent - the clipboard lives on the server, not on
   * the machine looking at the page - so it keeps the unsupported toast.
   */
  private async copyVideoToClipboard(image: OutputImage) {
    if (isBrowserMode) {
      this.showToast(locale.t("gallery.toast.copy_video_unsupported"), "error");
      return;
    }
    this.showToast(locale.t("gallery.toast.copying"), "info", true);
    try {
      const videoFilename = await this.resolveGalleryFilename(image);
      if (!videoFilename) {
        this.showToast(locale.t("gallery.toast.not_saved_yet"), "info");
        return;
      }
      const path = await getGalleryImagePath(videoFilename);
      await copyFileToClipboard(path);
      this.showToast(locale.t("gallery.toast.copied"), "success");
    } catch (e) {
      console.error("Failed to copy video to clipboard:", e);
      this.showToast(locale.t("gallery.toast.failed_copy"), "error");
    }
  }

  /** Write an image blob to the clipboard, with fallback for non-secure contexts (HTTP LAN). */
  private async writeBlobToClipboard(blob: Blob) {
    // navigator.clipboard.write requires a secure context (HTTPS or localhost).
    if (navigator.clipboard?.write) {
      try {
        await navigator.clipboard.write([new ClipboardItem({ [blob.type]: blob })]);
        return;
      } catch {
        // Clipboard API blocked — fall through to server fallback
      }
    }
    // Browser Clipboard API unavailable (HTTP context) — route through backend
    // which uses native OS clipboard tools (xclip/wl-copy/pbcopy/PowerShell).
    if (isBrowserMode) {
      const buf = await blob.arrayBuffer();
      const bytes = Array.from(new Uint8Array(buf));
      const ext = blob.type === "image/jpeg" ? "jpg"
        : blob.type === "image/webp" ? "webp"
        : "png";
      await copyBytesToClipboard(bytes, ext);
      return;
    }
    throw new Error(locale.t("common.clipboard_unavailable"));
  }

  /**
   * Copy an image to the clipboard from a blob URL (or an in-memory blob) via
   * the native Tauri clipboard or the browser Clipboard API.
   *
   * `sourceBlob` wins when supplied: reading it needs no `fetch`, so the
   * original bytes reach the clipboard untouched. That matters for NovelAI
   * output, whose provenance lives in ancillary PNG chunks that the
   * <img> + canvas fallback discards along with every other chunk.
   */
  async copyBlobToClipboard(
    blobUrl: string,
    metadata?: Record<string, string>,
    sourceBlob?: Blob,
  ) {
    this.showToast(locale.t("gallery.toast.copying"), "info", true);
    try {
      let bytes: number[] | null = null;
      let mimeType = "image/png";
      if (sourceBlob) {
        mimeType = sourceBlob.type || "image/png";
        bytes = await blobToBytes(sourceBlob);
      }
      if (!bytes && blobUrl) {
        try {
          const response = await fetch(blobUrl);
          if (!response.ok) throw new Error(`Failed to fetch image: ${response.status}`);
          const blob = await response.blob();
          mimeType = blob.type || "image/png";
          bytes = await blobToBytes(blob);
        } catch {
          // fetch on blob: URLs can be blocked by CSP (e.g. Cloudflare proxy).
          // Fall back to drawing through <img> + canvas to extract PNG bytes.
          // This re-encodes the pixels, so whatever chunks the source PNG
          // carried (NovelAI's Title/Description/Source/Comment) are gone.
          console.warn("Blob fetch failed; re-encoding via canvas — source PNG chunks will be lost");
          bytes = await this._blobUrlToPngBytes(blobUrl);
          mimeType = "image/png";
        }
      }
      if (!bytes) throw new Error(locale.t("gallery.error.image_bytes_unavailable"));

      // Always export as PNG — convert WebP blobs (JXL display copies) via canvas
      // so metadata embedding works and the image pastes correctly in all apps.
      // Bytes that already are a PNG pass through verbatim; re-encoding them
      // would strip the generator's own chunks for no gain.
      if (!isPngBytes(bytes)) {
        bytes = await this._blobToPngBytes(new Blob([new Uint8Array(bytes)], { type: mimeType }));
      }

      if (metadata) {
        bytes = await embedImageMetadataBytes(bytes, metadata);
      }

      if (isBrowserMode) {
        await this.writeBlobToClipboard(pngBlobFromBytes(bytes));
      } else {
        await copyBytesToClipboard(bytes, "png");
      }
      this.showToast(locale.t("gallery.toast.copied"), "success");
    } catch (e) {
      console.error("Failed to copy blob to clipboard:", e);
      this.showToast(locale.t("gallery.toast.failed_copy"), "error");
    }
  }

  /** Convert a blob URL to PNG bytes via <img> + canvas (CSP-safe). */
  private _blobUrlToPngBytes(blobUrl: string): Promise<number[]> {
    return new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => {
        const canvas = document.createElement("canvas");
        canvas.width = img.naturalWidth;
        canvas.height = img.naturalHeight;
        const ctx = canvas.getContext("2d");
        if (!ctx) { reject(new Error("Canvas 2D context unavailable")); return; }
        ctx.drawImage(img, 0, 0);
        canvas.toBlob((blob) => {
          if (!blob) { reject(new Error("Canvas toBlob failed")); return; }
          blob.arrayBuffer().then(
            (buf) => resolve(Array.from(new Uint8Array(buf))),
            reject,
          );
        }, "image/png");
      };
      img.onerror = () => reject(new Error("Failed to load blob URL as image"));
      img.src = blobUrl;
    });
  }

  /** Fetch a URL and return PNG bytes (canvas-converts WebP/JPEG/mislabeled blobs). */
  private async _fetchUrlToPngBytes(url: string): Promise<number[]> {
    try {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`Failed to fetch image: ${response.status}`);
      return this._blobToPngBytes(await response.blob());
    } catch {
      return this._blobUrlToPngBytes(url);
    }
  }

  /** Ensure bytes are PNG before metadata embed (re-encode JPEG/WebP/mislabeled PNG). */
  private async _ensurePngBytes(bytes: number[]): Promise<number[]> {
    if (isPngBytes(bytes)) return bytes;
    const blob = new Blob([new Uint8Array(bytes)]);
    return this._blobToPngBytes(blob);
  }

  private async _blobToPngBytes(blob: Blob): Promise<number[]> {
    if (blob.type === "image/png") {
      const bytes = await blobToBytes(blob);
      if (isPngBytes(bytes)) return bytes;
    }
    const url = URL.createObjectURL(blob);
    try {
      return await this._blobUrlToPngBytes(url);
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  private async _tempImageToPngBytes(tempFilename: string, outputFilename: string): Promise<number[]> {
    const isJxl = tempFilename.toLowerCase().endsWith(".jxl") || outputFilename.toLowerCase().endsWith(".jxl");
    const resp = await fetch(tempImageUrl(tempFilename, isJxl ? { format: "webp" } : undefined));
    if (!resp.ok) throw new Error(`Temp image fetch failed: ${resp.status}`);
    const blob = await resp.blob();
    return this._blobToPngBytes(blob);
  }

  /**
   * Ask before deleting one image, then delete it. The file (and a video's
   * poster) goes to the OS recycle bin, but its video draft and board
   * assignment do not come back with it, so every one-off delete button and
   * menu item goes through here. The lightbox trash and the bottom panel's
   * floating bar call deleteImage() directly: they are deliberate culling
   * flows meant for deleting image after image.
   */
  async confirmDeleteImage(image: OutputImage): Promise<boolean> {
    const message = image.linked_folder
      ? locale.t("gallery.delete_linked_confirm", { folder: image.linked_folder })
      : locale.t("gallery.delete_confirm");
    if (!confirm(message)) return false;
    await this.deleteImage(image);
    return true;
  }

  /** Delete an image from the gallery. */
  async deleteImage(image: OutputImage) {
    try {
      // An image deleted while its save is still in flight has no
      // gallery_filename yet. Skipping the disk delete then would let the save
      // land afterwards and bring the image back on the next launch.
      const galleryFilename = await this.resolveGalleryFilename(image);
      if (galleryFilename) {
        await deleteGalleryImage(galleryFilename);
        this._forgetAssignments([galleryFilename]);
      }
      if (image.url) {
        URL.revokeObjectURL(image.url);
      }
      const isTarget = (i: OutputImage) =>
        i === image || (!!galleryFilename && i.gallery_filename === galleryFilename);
      this.images = this.images.filter((i) => !isTarget(i));
      this.sessionImages = this.sessionImages.filter((i) => !isTarget(i));
      if (this.selectedImage && isTarget(this.selectedImage)) {
        this.closeLightbox();
      }
      if (this.lastSelectedImage && isTarget(this.lastSelectedImage)) {
        this.lastSelectedImage = null;
      }
    } catch (e) {
      console.error("Failed to delete image:", e);
    }
  }

  /**
   * Delete every image generated during this session — removes each from disk
   * (and the persistent gallery), revokes its blob URL, and clears the session
   * list. Mirrors deleteImage() applied to all session images at once.
   *
   * Pass `only` to restrict the sweep to a subset — video mode uses it so
   * "Delete all" clears the session's videos without touching its images.
   */
  async deleteAllSessionImages(only?: (image: OutputImage) => boolean) {
    await this.deleteImages(only ? this.sessionImages.filter(only) : this.sessionImages);
  }

  /**
   * Delete several images at once: each file goes to the recycle bin, then the
   * gallery lists and the stored assignments are updated once for the whole
   * batch instead of once per image. An image whose file could not be deleted
   * stays in the gallery. Returns how many were deleted.
   */
  async deleteImages(
    images: OutputImage[],
    onProgress?: (done: number, total: number) => void,
  ): Promise<number> {
    const targets = [...new Set(images)];
    if (targets.length === 0) return 0;

    const removed = new Set<OutputImage>();
    const deleted: string[] = [];
    let done = 0;
    for (const image of targets) {
      try {
        // Wait out an in-flight save, as deleteImage() does.
        const galleryFilename = await this.resolveGalleryFilename(image);
        if (galleryFilename) {
          await deleteGalleryImage(galleryFilename);
          deleted.push(galleryFilename);
        }
        if (image.url) {
          URL.revokeObjectURL(image.url);
        }
        removed.add(image);
      } catch (e) {
        console.error("Failed to delete image:", e);
      }
      onProgress?.(++done, targets.length);
    }

    const deletedNames = new Set(deleted);
    const isTarget = (i: OutputImage) =>
      removed.has(i) || (!!i.gallery_filename && deletedNames.has(i.gallery_filename));
    this._forgetAssignments(deleted);
    this.images = this.images.filter((i) => !isTarget(i));
    this.sessionImages = this.sessionImages.filter((i) => !isTarget(i));
    if (this.selectedImage && isTarget(this.selectedImage)) {
      this.closeLightbox();
    }
    if (this.lastSelectedImage && isTarget(this.lastSelectedImage)) {
      this.lastSelectedImage = null;
    }
    if (this.comparePin && isTarget(this.comparePin)) this.comparePin = null;
    return removed.size;
  }

  // ---------------------------------------------------------------------------
  // Delete with undo
  // ---------------------------------------------------------------------------

  /** How long a delete can be undone before the files go to the recycle bin. */
  static readonly UNDO_DELETE_MS = 7000;

  /**
   * Images taken off the gallery but not yet deleted from disk. Their files
   * and their board, favourite and rating marks are untouched until the undo
   * window closes, so Undo only has to put them back in the list.
   */
  private _pendingDelete: {
    images: OutputImage[];
    session: Set<OutputImage>;
    timer: ReturnType<typeof setTimeout>;
  } | null = null;
  /** Gallery files held by a pending delete, so a refresh does not list them again. */
  private _pendingDeleteNames = new Set<string>();

  /**
   * Remove images from the gallery now and delete their files once the undo
   * window closes. A toast offers Undo until then. A second delete, a refresh
   * of the page or leaving it finishes the first one straight away.
   */
  deleteImagesWithUndo(images: OutputImage[]) {
    const targets = new Set(images);
    if (targets.size === 0) return;
    void this.finishPendingDelete();

    const session = new Set(this.sessionImages.filter((i) => targets.has(i)));
    this.images = this.images.filter((i) => !targets.has(i));
    this.sessionImages = this.sessionImages.filter((i) => !targets.has(i));
    if (this.selectedImage && targets.has(this.selectedImage)) this.closeLightbox();
    if (this.lastSelectedImage && targets.has(this.lastSelectedImage)) this.lastSelectedImage = null;
    if (this.comparePin && targets.has(this.comparePin)) this.comparePin = null;

    const pending = {
      images: [...targets],
      session,
      timer: setTimeout(() => void this.finishPendingDelete(), GalleryStore.UNDO_DELETE_MS),
    };
    this._pendingDelete = pending;
    for (const image of pending.images) {
      if (image.gallery_filename) this._pendingDeleteNames.add(image.gallery_filename);
    }
    this.showToast(locale.t("gallery.bulk.toast_deleted", { count: String(targets.size) }), "success", {
      durationMs: GalleryStore.UNDO_DELETE_MS,
      actionLabel: locale.t("gallery.undo"),
      onAction: () => this.undoPendingDelete(),
    });
  }

  /** Put the images of the pending delete back. Nothing was deleted yet. */
  undoPendingDelete() {
    const pending = this._pendingDelete;
    if (!pending) return;
    clearTimeout(pending.timer);
    this._pendingDelete = null;
    this._releasePendingNames(pending.images);
    this._restoreImages(pending.images, pending.session);
  }

  private _releasePendingNames(images: OutputImage[]) {
    for (const image of images) {
      if (image.gallery_filename) this._pendingDeleteNames.delete(image.gallery_filename);
    }
  }

  private _restoreImages(images: OutputImage[], session: Set<OutputImage>) {
    const present = new Set(this.images);
    const back = images.filter((i) => !present.has(i));
    this.images = [...back, ...this.images];
    const inSession = new Set(this.sessionImages);
    const sessionBack = back.filter((i) => session.has(i) && !inSession.has(i));
    if (sessionBack.length > 0) {
      this.sessionImages = [...sessionBack, ...this.sessionImages].sort(
        (a, b) => (b.generated_at_ms ?? 0) - (a.generated_at_ms ?? 0),
      );
    }
  }

  /** Delete the files of the pending delete now. An image that fails comes back. */
  async finishPendingDelete(): Promise<void> {
    const pending = this._pendingDelete;
    if (!pending) return;
    clearTimeout(pending.timer);
    this._pendingDelete = null;
    const deleted: string[] = [];
    const failed: OutputImage[] = [];
    for (const image of pending.images) {
      try {
        const galleryFilename = await this.resolveGalleryFilename(image);
        if (galleryFilename) {
          await deleteGalleryImage(galleryFilename);
          deleted.push(galleryFilename);
        }
        if (image.url) URL.revokeObjectURL(image.url);
      } catch (e) {
        console.error("Failed to delete image:", e);
        failed.push(image);
      }
    }
    this._releasePendingNames(pending.images);
    this._forgetAssignments(deleted);
    if (failed.length > 0) {
      this._restoreImages(failed, pending.session);
      this.showToast(locale.t("gallery.bulk.toast_delete_failed", { count: String(failed.length) }), "error");
    }
  }

  private inferModeFromFilename(image: OutputImage): GenerationMode {
    const n = `${image.filename} ${image.gallery_filename ?? ""}`.toLowerCase();
    if (n.includes("image_edit")) return "image_edit";
    if (n.includes("outpaint")) return "outpainting";
    if (n.includes("inpaint") || n.includes("mask")) return "inpainting";
    if (n.includes("img2img") || n.includes("upscale")) return "img2img";
    return "txt2img";
  }

  /** Re-scan legacy gallery metadata and migrate old filenames to include mode metadata. */
  async rescanMetadata() {
    if (this.loading || this.refreshing) return;
    this.loading = true;
    try {
      let migrated = 0;
      for (const image of this.images) {
        const current = image.gallery_filename;
        if (!current) continue;
        // A linked folder's files belong to the user; never rename them.
        if (image.linked_folder) continue;
        if (current.includes("__")) continue;

        const mode = image.generation_mode ?? this.inferModeFromFilename(image);
        const promptId = image.prompt_id || "unknown";
        const newFilename = `${promptId}__${mode}__${image.filename}`;

        try {
          const renamed = await renameGalleryImage(current, newFilename);
          image.gallery_filename = renamed;
          this._moveAssignments(current, renamed);
          image.generation_mode = mode;
          migrated += 1;
        } catch (e) {
          // Keep scanning remaining files even if one rename fails.
          console.error(`Failed to migrate gallery filename ${current}:`, e);
        }
      }

      if (migrated > 0) {
        // Close lightbox before revoking blob URLs — the lightbox may be
        // displaying one of these blobs, which would cause ERR_FILE_NOT_FOUND.
        if (this.lightboxOpen) this.closeLightbox();
        for (const image of this.images) {
          if (image.url) URL.revokeObjectURL(image.url);
        }
        this.images = [];
        this.sessionImages = [];
        await this.loadFromDisk();
      }

      this.showToast(
        migrated > 0
          ? locale.t("gallery.toast.rescan_migrated", { count: String(migrated) })
          : locale.t("gallery.toast.rescan_none"),
        migrated > 0 ? "success" : "info"
      );
    } catch (e) {
      console.error("Failed to re-scan gallery metadata:", e);
      this.showToast(locale.t("gallery.toast.rescan_failed"), "error");
    } finally {
      this.loading = false;
    }
  }

  // ---------------------------------------------------------------------------
  // Storage info & expiry
  // ---------------------------------------------------------------------------

  /** Whether images have an expiry policy (browser mode with limits). */
  get hasExpiry(): boolean {
    return !!this.storageInfo && this.storageInfo.expiry_secs > 0;
  }

  /** Storage usage as a percentage (0-100). 0 if unlimited. */
  get storagePercent(): number {
    if (!this.storageInfo || this.storageInfo.limit_bytes === 0) return 0;
    return Math.min(100, (this.storageInfo.usage_bytes / this.storageInfo.limit_bytes) * 100);
  }

  /** Human-readable storage usage string, e.g., "1.2 GB / 2.0 GB". */
  get storageLabel(): string {
    if (!this.storageInfo) return "";
    const fmt = (b: number) => locale.formatBytes(b);
    if (this.storageInfo.limit_bytes === 0) return fmt(this.storageInfo.usage_bytes);
    return `${fmt(this.storageInfo.usage_bytes)} / ${fmt(this.storageInfo.limit_bytes)}`;
  }

  /** Number of images expiring within 24 hours. */
  get expiringWithin24h(): number {
    if (!this.storageInfo) return 0;
    return this.storageInfo.images.filter(
      (img) => img.expires_in_secs > 0 && img.expires_in_secs <= 86400,
    ).length;
  }

  /** Fetch storage info from the server. Call after login and after saves. */
  async refreshStorageInfo() {
    try {
      this.storageInfo = await getStorageInfo();
    } catch (e) {
      console.error("Failed to fetch storage info:", e);
    }
  }

  /** Collect gallery board preferences for server-side sync. */
  collectPrefs(): unknown {
    return {
      boardAssignments: this.boardAssignments,
      customBoards: this.customBoards,
      favourites: this.favourites,
      ratings: this.ratings,
      nsfw: this.nsfwPrefs(),
    };
  }

  /** Apply gallery board preferences fetched from server. */
  applyServerPrefs(data: any): void {
    try {
      if (data?.boardAssignments && typeof data.boardAssignments === "object") {
        this.boardAssignments = data.boardAssignments as Record<string, string>;
        this.saveBoardAssignments();
      }
      if (Array.isArray(data?.customBoards)) {
        this.customBoards = data.customBoards.filter(
          (name: unknown) => typeof name === "string" && !!name && name !== "Unsorted",
        );
        this.saveCustomBoards();
      }
      if (data?.favourites !== undefined) {
        this.favourites = filterRecord(data.favourites, isTrue);
        writeJson(GALLERY_FAVOURITES_KEY, this.favourites);
      }
      if (data?.ratings !== undefined) {
        this.ratings = filterRecord(data.ratings, isRating);
        writeJson(GALLERY_RATINGS_KEY, this.ratings);
      }
      if (data?.nsfw !== undefined) {
        this.applyNsfwPrefs(data.nsfw);
        writeJson(GALLERY_NSFW_KEY, this.nsfwPrefs());
      }
    } catch (e) {
      console.error("gallery: applyServerPrefs failed", e);
    }
  }
}

export const gallery = new GalleryStore();
