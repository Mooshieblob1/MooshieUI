import {
  listInterrogatorModels,
  deleteInterrogatorModel,
  taggerInterrogate,
  taggerDetectArtists,
  taggerDownloadModel,
  taggerUnloadModels,
  taggerPythonStatus,
  taggerExportBatchZip,
  taggerBooruArtistInfo,
  taggerBooruArtistPreview,
  installPipPackage,
  loadGalleryImagePng,
  loadGalleryImageDisplay,
  readClipboardImageSafe,
} from "../utils/api.js";
import { ipcListen, isTauri } from "../utils/ipc.js";
import { fetchModelPreviewImageBytes } from "../utils/modelPreviewImage.js";
import { embedTagsInPngBlob } from "../utils/pngTagEmbed.js";
import {
  buildFormattedTagString,
  buildProcessedTags,
  DEFAULT_CATEGORY_THRESHOLDS,
  DEFAULT_TAGGER_SETTINGS,
  normalizeTagName,
  resolveThresholdsOnModelChange,
  type ProcessedTag,
  type TaggerFormatSettings,
} from "../utils/taggerFormat.js";
import type {
  CategoryThresholds,
  InterrogationResult,
  InterrogatorModelStatus,
  OutputImage,
  TagResult,
  TaggerPythonStatus,
} from "../types/index.js";

const PREFS_KEY = "mooshieui.tagger.prefs.v1";

export type TaggerItemSource =
  | { kind: "base64"; base64: string; blob: Blob }
  | { kind: "gallery"; galleryFilename: string; image: OutputImage }
  | { kind: "path"; filePath: string; blob: Blob | null };

export interface TaggerItem {
  id: string;
  name: string;
  previewUrl: string;
  ownedPreviewUrl: boolean;
  source: TaggerItemSource;
  status: "pending" | "running" | "done" | "error";
  result: InterrogationResult | null;
  artistMatches: TagResult[] | null;
  detectingArtists: boolean;
  excludedTags: Set<string>;
  error: string | null;
}

interface PersistedPrefs {
  modelId?: string;
  simpleMode?: boolean;
  keepThresholds?: boolean;
  thresholds?: Partial<CategoryThresholds>;
  booruFormat?: boolean;
  removeUnderscores?: boolean;
  useEscape?: boolean;
  includeRanks?: boolean;
  maxTags?: number;
  whitelist?: string;
  blacklist?: string;
  randomize?: boolean;
  autoDetectArtists?: boolean;
  useSafebooru?: boolean;
}

export function uint8ToBase64(bytes: Uint8Array): string {
  const chunkSize = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function base64ToBlob(base64: string, mime: string): Blob {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Blob([bytes], { type: mime });
}

function triggerBlobDownload(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function stripExt(name: string): string {
  const base = name.split(/[\\/]/).pop() ?? name;
  return base.replace(/\.[^.]+$/, "") || "image";
}

class TaggerStore {
  models = $state<InterrogatorModelStatus[]>([]);
  pythonStatus = $state<TaggerPythonStatus | null>(null);
  modelId = $state("wd-eva02-large-tagger-v3");
  simpleMode = $state(true);
  keepThresholds = $state(false);
  thresholds = $state<CategoryThresholds>({ ...DEFAULT_CATEGORY_THRESHOLDS });
  booruFormat = $state(DEFAULT_TAGGER_SETTINGS.booruFormat);
  removeUnderscores = $state(DEFAULT_TAGGER_SETTINGS.removeUnderscores);
  useEscape = $state(DEFAULT_TAGGER_SETTINGS.useEscape);
  includeRanks = $state(DEFAULT_TAGGER_SETTINGS.includeRanks);
  maxTags = $state(DEFAULT_TAGGER_SETTINGS.maxTags);
  whitelist = $state(DEFAULT_TAGGER_SETTINGS.whitelist);
  blacklist = $state(DEFAULT_TAGGER_SETTINGS.blacklist);
  randomize = $state(DEFAULT_TAGGER_SETTINGS.randomize);
  autoDetectArtists = $state(false);
  useSafebooru = $state(true);

  items = $state<TaggerItem[]>([]);
  selectedId = $state<string | null>(null);

  busy = $state(false);
  batchCancelled = $state(false);
  downloadingModelId = $state<string | null>(null);
  installingTimm = $state(false);
  downloadProgress = $state<{ filename: string; downloaded: number; total: number } | null>(null);
  stage = $state<string | null>(null);
  batchProgress = $state<{ done: number; total: number } | null>(null);
  error = $state<string | null>(null);

  artistPostCounts = $state<Record<string, Record<string, number>>>({
    safebooru: {},
    danbooru: {},
  });
  artistPreviewCache = $state<Record<string, string | null>>({});

  private nextItemSeq = 1;
  private initialized = false;

  constructor() {
    this.loadPrefs();
  }

  get activeModel(): InterrogatorModelStatus | undefined {
    return this.models.find((m) => m.id === this.modelId);
  }

  get selectedItem(): TaggerItem | undefined {
    return this.items.find((it) => it.id === this.selectedId) ?? this.items[0];
  }

  get formatSettings(): TaggerFormatSettings {
    return {
      thresholds: { ...this.thresholds },
      booruFormat: this.booruFormat,
      removeUnderscores: this.removeUnderscores,
      useEscape: this.useEscape,
      includeRanks: this.includeRanks,
      maxTags: this.maxTags,
      whitelist: this.whitelist,
      blacklist: this.blacklist,
      randomize: this.randomize,
      filterLowConfSkinTags: true,
    };
  }

  private loadPrefs() {
    try {
      const raw = localStorage.getItem(PREFS_KEY);
      if (!raw) return;
      const p = JSON.parse(raw) as PersistedPrefs;
      if (p.modelId) this.modelId = p.modelId;
      if (typeof p.simpleMode === "boolean") this.simpleMode = p.simpleMode;
      if (typeof p.keepThresholds === "boolean") this.keepThresholds = p.keepThresholds;
      if (p.thresholds) {
        this.thresholds = { ...DEFAULT_CATEGORY_THRESHOLDS, ...p.thresholds };
      }
      if (typeof p.booruFormat === "boolean") this.booruFormat = p.booruFormat;
      if (typeof p.removeUnderscores === "boolean") this.removeUnderscores = p.removeUnderscores;
      if (typeof p.useEscape === "boolean") this.useEscape = p.useEscape;
      if (typeof p.includeRanks === "boolean") this.includeRanks = p.includeRanks;
      if (typeof p.maxTags === "number") this.maxTags = Math.max(0, p.maxTags);
      if (typeof p.whitelist === "string") this.whitelist = p.whitelist;
      if (typeof p.blacklist === "string") this.blacklist = p.blacklist;
      if (typeof p.randomize === "boolean") this.randomize = p.randomize;
      if (typeof p.autoDetectArtists === "boolean") this.autoDetectArtists = p.autoDetectArtists;
      if (typeof p.useSafebooru === "boolean") this.useSafebooru = p.useSafebooru;
    } catch {
      /* ignore corrupt prefs */
    }
  }

  savePrefs() {
    try {
      const payload: PersistedPrefs = {
        modelId: this.modelId,
        simpleMode: this.simpleMode,
        keepThresholds: this.keepThresholds,
        thresholds: { ...this.thresholds },
        booruFormat: this.booruFormat,
        removeUnderscores: this.removeUnderscores,
        useEscape: this.useEscape,
        includeRanks: this.includeRanks,
        maxTags: this.maxTags,
        whitelist: this.whitelist,
        blacklist: this.blacklist,
        randomize: this.randomize,
        autoDetectArtists: this.autoDetectArtists,
        useSafebooru: this.useSafebooru,
      };
      localStorage.setItem(PREFS_KEY, JSON.stringify(payload));
    } catch {
      /* ignore quota errors */
    }
  }

  async ensureInitialized() {
    if (!this.initialized) {
      this.initialized = true;
      await Promise.all([this.refreshModels(), this.refreshPythonStatus()]);
    }
  }

  async refreshModels() {
    try {
      const list = await listInterrogatorModels();
      this.models = list;
      if (list.length > 0 && !list.some((m) => m.id === this.modelId && !m.is_artist_detector)) {
        const firstTagger = list.find((m) => !m.is_artist_detector);
        if (firstTagger) {
          this.modelId = firstTagger.id;
          this.thresholds = { ...firstTagger.default_thresholds };
          this.savePrefs();
        }
      }
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  async refreshPythonStatus() {
    try {
      this.pythonStatus = await taggerPythonStatus();
    } catch {
      this.pythonStatus = null;
    }
  }

  selectModel(id: string) {
    this.modelId = id;
    const model = this.models.find((m) => m.id === id);
    this.thresholds = resolveThresholdsOnModelChange(model, this.thresholds, this.keepThresholds);
    this.savePrefs();
  }

  resetThresholds() {
    const model = this.activeModel;
    this.thresholds = model ? { ...model.default_thresholds } : { ...DEFAULT_CATEGORY_THRESHOLDS };
    this.savePrefs();
  }

  async downloadModel(id: string) {
    if (this.downloadingModelId) return;
    this.downloadingModelId = id;
    this.error = null;
    this.downloadProgress = null;
    const unlisten = await ipcListen("interrogator:download_progress", (ev) => {
      this.downloadProgress = ev.payload.done ? null : ev.payload;
    });
    try {
      await taggerDownloadModel(id);
      await this.refreshModels();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    } finally {
      unlisten();
      this.downloadingModelId = null;
      this.downloadProgress = null;
    }
  }

  async deleteModel(id: string) {
    try {
      await deleteInterrogatorModel(id);
      await this.refreshModels();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  async unloadModels() {
    try {
      await taggerUnloadModels();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  async installTimm() {
    if (this.installingTimm) return;
    this.installingTimm = true;
    this.error = null;
    try {
      await installPipPackage("timm");
      await this.refreshPythonStatus();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    } finally {
      this.installingTimm = false;
    }
  }

  private pushItem(item: TaggerItem, select = false) {
    this.items = [...this.items, item];
    if (select || !this.selectedId) {
      this.selectedId = item.id;
    }
  }

  async addFiles(files: File[], replaceSingle = false) {
    const imageFiles = files.filter((f) => /\.(png|jpe?g|webp|gif|bmp)$/i.test(f.name) || f.type.startsWith("image/"));
    if (imageFiles.length === 0) return;
    if (replaceSingle) this.clearItems();
    for (let i = 0; i < imageFiles.length; i++) {
      const file = imageFiles[i];
      const bytes = new Uint8Array(await file.arrayBuffer());
      const blob = new Blob([bytes], { type: file.type || "image/png" });
      const previewUrl = URL.createObjectURL(blob);
      this.pushItem(
        {
          id: `tag-${Date.now()}-${this.nextItemSeq++}`,
          name: file.name || `image_${i + 1}.png`,
          previewUrl,
          ownedPreviewUrl: true,
          source: { kind: "base64", base64: uint8ToBase64(bytes), blob },
          status: "pending",
          result: null,
          artistMatches: null,
          detectingArtists: false,
          excludedTags: new Set(),
          error: null,
        },
        i === 0 && (replaceSingle || this.items.length === 0),
      );
    }
  }

  async addFilePaths(paths: string[]) {
    const imagePaths = paths.filter((p) => /\.(png|jpe?g|webp|gif|bmp)$/i.test(p));
    if (imagePaths.length === 0) return;
    for (let i = 0; i < imagePaths.length; i++) {
      const filePath = imagePaths[i];
      const name = filePath.split(/[\\/]/).pop() ?? `image_${i + 1}.png`;
      let blob: Blob | null = null;
      let previewUrl = "";
      let owned = false;
      if (isTauri) {
        try {
          const { readFile } = await import("@tauri-apps/plugin-fs");
          const bytes = await readFile(filePath);
          blob = new Blob([bytes]);
          previewUrl = URL.createObjectURL(blob);
          owned = true;
        } catch {
          previewUrl = "";
        }
      }
      this.pushItem(
        {
          id: `tag-${Date.now()}-${this.nextItemSeq++}`,
          name,
          previewUrl,
          ownedPreviewUrl: owned,
          source: { kind: "path", filePath, blob },
          status: "pending",
          result: null,
          artistMatches: null,
          detectingArtists: false,
          excludedTags: new Set(),
          error: null,
        },
        i === 0 && this.items.length === 0,
      );
    }
  }

  async addClipboardImage(): Promise<boolean> {
    this.error = null;
    try {
      const bytes = await readClipboardImageSafe();
      if (!bytes || bytes.length === 0) return false;
      const u8 = new Uint8Array(bytes);
      const blob = new Blob([u8], { type: "image/png" });
      const previewUrl = URL.createObjectURL(blob);
      const id = `tag-${Date.now()}-${this.nextItemSeq++}`;
      this.pushItem(
        {
          id,
          name: `clipboard_${this.nextItemSeq}.png`,
          previewUrl,
          ownedPreviewUrl: true,
          source: { kind: "base64", base64: uint8ToBase64(u8), blob },
          status: "pending",
          result: null,
          artistMatches: null,
          detectingArtists: false,
          excludedTags: new Set(),
          error: null,
        },
        true,
      );
      return true;
    } catch {
      return false;
    }
  }

  async addGalleryImages(images: OutputImage[], selectFirst = true) {
    for (let i = 0; i < images.length; i++) {
      const img = images[i];
      const id = `tag-${Date.now()}-${this.nextItemSeq++}`;
      const existingUrl = img.thumbnailUrl || img.url || "";
      if (img.gallery_filename) {
        let previewUrl = existingUrl;
        let owned = false;
        if (!previewUrl) {
          try {
            const bytes = await loadGalleryImageDisplay(img.gallery_filename);
            const ext = img.gallery_filename.split(".").pop()?.toLowerCase() ?? "png";
            const mimeType =
              ext === "jxl" || ext === "webp"
                ? "image/webp"
                : ext === "jpg" || ext === "jpeg"
                  ? "image/jpeg"
                  : "image/png";
            previewUrl = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: mimeType }));
            owned = true;
          } catch {
            previewUrl = "";
          }
        }
        this.pushItem(
          {
            id,
            name: img.gallery_filename,
            previewUrl,
            ownedPreviewUrl: owned,
            source: { kind: "gallery", galleryFilename: img.gallery_filename, image: img },
            status: "pending",
            result: null,
            artistMatches: null,
            detectingArtists: false,
            excludedTags: new Set(),
            error: null,
          },
          selectFirst && i === 0,
        );
      } else if (existingUrl) {
        await this.openWithImageUrl(existingUrl, img.filename || `image_${i + 1}.png`, false);
      }
    }
  }

  async openWithGalleryImage(image: OutputImage) {
    await this.addGalleryImages([image], true);
  }

  async openWithImageUrl(url: string, name = "image.png", select = true) {
    try {
      const { bytes } = await fetchModelPreviewImageBytes(url, name);
      const u8 = new Uint8Array(bytes);
      const blob = new Blob([u8], { type: "image/png" });
      const previewUrl = URL.createObjectURL(blob);
      const id = `tag-${Date.now()}-${this.nextItemSeq++}`;
      this.pushItem(
        {
          id,
          name,
          previewUrl,
          ownedPreviewUrl: true,
          source: { kind: "base64", base64: uint8ToBase64(u8), blob },
          status: "pending",
          result: null,
          artistMatches: null,
          detectingArtists: false,
          excludedTags: new Set(),
          error: null,
        },
        select,
      );
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  removeItem(itemId: string) {
    const idx = this.items.findIndex((it) => it.id === itemId);
    if (idx === -1) return;
    const target = this.items[idx];
    if (target.ownedPreviewUrl && target.previewUrl) {
      URL.revokeObjectURL(target.previewUrl);
    }
    this.items = this.items.filter((it) => it.id !== itemId);
    if (this.selectedId === itemId) {
      this.selectedId = this.items[Math.min(idx, this.items.length - 1)]?.id ?? null;
    }
  }

  clearItems() {
    for (const it of this.items) {
      if (it.ownedPreviewUrl && it.previewUrl) {
        URL.revokeObjectURL(it.previewUrl);
      }
    }
    this.items = [];
    this.selectedId = null;
    this.error = null;
    this.batchProgress = null;
  }

  private sourcePayload(source: TaggerItemSource): {
    imageBase64?: string;
    galleryFilename?: string;
    filePath?: string;
  } {
    if (source.kind === "base64") return { imageBase64: source.base64 };
    if (source.kind === "gallery") return { galleryFilename: source.galleryFilename };
    return { filePath: source.filePath };
  }

  private patchItem(itemId: string, patch: Partial<TaggerItem>) {
    this.items = this.items.map((it) => (it.id === itemId ? { ...it, ...patch } : it));
  }

  private minCategoryFloor(): number {
    const vals = [
      this.thresholds.general,
      this.thresholds.character,
      this.thresholds.copyright,
      this.thresholds.artist,
      this.thresholds.meta,
    ].filter((v) => v > 0);
    const min = vals.length > 0 ? Math.min(...vals) : 0.03;
    return Math.min(0.03, Math.max(0.01, min));
  }

  async runOne(itemId: string) {
    const item = this.items.find((it) => it.id === itemId);
    if (!item) return;
    this.error = null;
    this.patchItem(itemId, { status: "running", error: null });

    try {
      const result = await taggerInterrogate({
        modelId: this.modelId,
        ...this.sourcePayload(item.source),
        floorThreshold: this.minCategoryFloor(),
        detectArtists: this.autoDetectArtists,
        artistTopK: 10,
      });

      let artistMatches: TagResult[] | null = item.artistMatches;
      if (this.autoDetectArtists) {
        const combinedArtists = [
          ...result.artist_tags,
          ...(result.artist_detection?.below_threshold ?? []),
        ].sort((a, b) => b.confidence - a.confidence);
        artistMatches = combinedArtists;
        void this.fetchArtistCounts(combinedArtists.map((a) => a.name));
      }

      this.patchItem(itemId, {
        status: "done",
        result,
        artistMatches,
        excludedTags: new Set(),
        error: null,
      });
      await this.refreshModels();
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      this.patchItem(itemId, { status: "error", error: msg });
      this.error = msg;
    }
  }

  async runSelected() {
    const target = this.selectedItem;
    if (!target || this.busy) return;
    this.busy = true;
    this.stage = null;
    this.downloadProgress = null;
    const unlistenDl = await ipcListen("interrogator:download_progress", (ev) => {
      this.downloadProgress = ev.payload.done ? null : ev.payload;
    });
    const unlistenStage = await ipcListen("interrogator:stage", (ev) => {
      this.stage = ev.payload;
    });
    try {
      await this.runOne(target.id);
    } finally {
      unlistenDl();
      unlistenStage();
      this.busy = false;
      this.stage = null;
      this.downloadProgress = null;
    }
  }

  async runBatch(onlyPending = false) {
    if (this.busy || this.items.length === 0) return;
    const targets = onlyPending
      ? this.items.filter((it) => it.status !== "done")
      : [...this.items];
    if (targets.length === 0) return;

    this.busy = true;
    this.batchCancelled = false;
    this.stage = null;
    this.downloadProgress = null;
    this.batchProgress = { done: 0, total: targets.length };

    const unlistenDl = await ipcListen("interrogator:download_progress", (ev) => {
      this.downloadProgress = ev.payload.done ? null : ev.payload;
    });
    const unlistenStage = await ipcListen("interrogator:stage", (ev) => {
      this.stage = ev.payload;
    });

    try {
      for (let i = 0; i < targets.length; i++) {
        if (this.batchCancelled) break;
        this.selectedId = targets[i].id;
        await this.runOne(targets[i].id);
        this.batchProgress = { done: i + 1, total: targets.length };
      }
    } finally {
      unlistenDl();
      unlistenStage();
      this.busy = false;
      this.stage = null;
      this.downloadProgress = null;
    }
  }

  cancelBatch() {
    this.batchCancelled = true;
  }

  async runArtistDetection(itemId: string) {
    const item = this.items.find((it) => it.id === itemId);
    if (!item || item.detectingArtists) return;
    this.patchItem(itemId, { detectingArtists: true });
    const unlistenDl = await ipcListen("interrogator:download_progress", (ev) => {
      this.downloadProgress = ev.payload.done ? null : ev.payload;
    });
    try {
      const matches = await taggerDetectArtists({
        ...this.sourcePayload(item.source),
        topK: 10,
      });
      this.patchItem(itemId, { artistMatches: matches, detectingArtists: false });
      await this.refreshModels();
      void this.fetchArtistCounts(matches.map((m) => m.name));
    } catch (e) {
      this.patchItem(itemId, { detectingArtists: false });
      this.error = e instanceof Error ? e.message : String(e);
    } finally {
      unlistenDl();
      this.downloadProgress = null;
    }
  }

  toggleTag(itemId: string, tagName: string) {
    const item = this.items.find((it) => it.id === itemId);
    if (!item) return;
    const norm = normalizeTagName(tagName);
    const next = new Set(item.excludedTags);
    if (next.has(norm)) {
      next.delete(norm);
    } else {
      next.add(norm);
    }
    this.patchItem(itemId, { excludedTags: next });
  }

  blacklistTag(tagName: string) {
    const norm = normalizeTagName(tagName);
    const current = this.blacklist
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    if (!current.some((t) => normalizeTagName(t) === norm)) {
      this.blacklist = [...current, tagName].join(", ");
      this.savePrefs();
    }
  }

  processedTagsFor(item: TaggerItem | undefined): ProcessedTag[] {
    if (!item?.result) return [];
    return buildProcessedTags(item.result, this.formatSettings, item.excludedTags);
  }

  formattedStringFor(item: TaggerItem | undefined): string {
    return buildFormattedTagString(this.processedTagsFor(item), this.formatSettings);
  }

  async exportBatchZip() {
    const entries = this.items
      .filter((it) => it.status === "done" && it.result)
      .map((it) => ({
        filename: it.name,
        content: this.formattedStringFor(it),
      }));
    if (entries.length === 0) return;
    const b64 = await taggerExportBatchZip(entries);
    triggerBlobDownload(base64ToBlob(b64, "application/zip"), "tagger_captions.zip");
  }

  async downloadPngWithTags(item: TaggerItem, prompt: string) {
    let sourceBlob: Blob | null = null;
    if (item.source.kind === "base64") {
      sourceBlob = item.source.blob;
    } else if (item.source.kind === "path") {
      sourceBlob = item.source.blob;
      if (!sourceBlob && isTauri) {
        const { readFile } = await import("@tauri-apps/plugin-fs");
        sourceBlob = new Blob([await readFile(item.source.filePath)]);
      }
    } else if (item.source.kind === "gallery") {
      const pngBytes = await loadGalleryImagePng(item.source.galleryFilename);
      sourceBlob = new Blob([new Uint8Array(pngBytes)], { type: "image/png" });
    }
    if (!sourceBlob) {
      throw new Error("Could not load source image bytes");
    }
    const taggedBlob = await embedTagsInPngBlob(sourceBlob, prompt);
    triggerBlobDownload(taggedBlob, `${stripExt(item.name)}_tagged.png`);
  }

  async fetchArtistCounts(names: string[]) {
    if (names.length === 0) return;
    const hostKey = this.useSafebooru ? "safebooru" : "danbooru";
    const missing = names.filter((n) => this.artistPostCounts[hostKey]?.[n] === undefined);
    if (missing.length === 0) return;
    try {
      const counts = await taggerBooruArtistInfo(missing, this.useSafebooru);
      this.artistPostCounts = {
        ...this.artistPostCounts,
        [hostKey]: {
          ...this.artistPostCounts[hostKey],
          ...counts,
        },
      };
    } catch {
      /* post count badges are optional */
    }
  }

  async fetchArtistPreview(artist: string): Promise<string | null> {
    const hostKey = this.useSafebooru ? "safebooru" : "danbooru";
    const cacheKey = `${hostKey}:${artist}`;
    if (cacheKey in this.artistPreviewCache) {
      return this.artistPreviewCache[cacheKey];
    }
    try {
      const dataUri = await taggerBooruArtistPreview(artist, this.useSafebooru);
      this.artistPreviewCache = { ...this.artistPreviewCache, [cacheKey]: dataUri };
      return dataUri;
    } catch {
      this.artistPreviewCache = { ...this.artistPreviewCache, [cacheKey]: null };
      return null;
    }
  }
}

export const tagger = new TaggerStore();
