import type {
  OutputImage,
  SemanticDownloadProgress,
  SemanticImageMap,
  SemanticIndexProgress,
  SemanticMatch,
  SemanticStatus,
} from "../types/index.js";
import {
  onSemanticDownloadProgress,
  onSemanticIndexProgress,
  semanticCancelIndex,
  semanticDownloadModel,
  semanticImageMap,
  semanticSearchImage,
  semanticSearchText,
  semanticStartIndex,
  semanticStatus,
} from "../utils/api.js";
import {
  applySemanticScores,
  outputImageSemanticKey,
} from "../utils/semanticGallery.js";

export type GallerySearchMode = "text" | "semantic";

class SemanticStore {
  searchMode = $state<GallerySearchMode>("text");
  status = $state<SemanticStatus | null>(null);
  statusLoading = $state(false);
  downloading = $state(false);
  downloadProgress = $state<SemanticDownloadProgress | null>(null);
  indexProgress = $state<SemanticIndexProgress | null>(null);

  resultsActive = $state(false);
  searching = $state(false);
  error = $state<string | null>(null);
  /** Description label for current active query ("Similar to foo.png" or query text). */
  activeQueryLabel = $state<string | null>(null);
  /** Kind of active query ("text" | "gallery" | "upload"). */
  activeQueryKind = $state<"text" | "gallery" | "upload" | null>(null);
  /** Gallery filename of query image when triggered from "Find Similar". */
  activeQueryFilename = $state<string | null>(null);
  /** Data URL preview when user uploaded/dropped an external reference image. */
  activeQueryPreviewUrl = $state<string | null>(null);

  matches = $state<SemanticMatch[]>([]);
  scoreByKey = $state<Map<string, number>>(new Map());

  imageMap = $state<SemanticImageMap | null>(null);
  imageMapLoading = $state(false);
  imageMapError = $state<string | null>(null);
  imageMapOpen = $state(false);

  private _listenersBound = false;
  private _searchToken = 0;
  private _lastLoadedIndexedCount = -1;

  async ensureListeners(): Promise<void> {
    if (this._listenersBound) return;
    this._listenersBound = true;
    try {
      await onSemanticDownloadProgress((prog) => {
        this.downloadProgress = prog;
        if (prog.done) {
          this.downloading = false;
          void this.refreshStatus();
        } else {
          this.downloading = true;
        }
      });
      await onSemanticIndexProgress((prog) => {
        this.indexProgress = prog;
        if (this.status) {
          this.status = {
            ...this.status,
            indexing: prog.indexing,
            indexed_count: Math.max(this.status.indexed_count, prog.done),
            total_count: prog.total || this.status.total_count,
          };
        }
        if (!prog.indexing) {
          void this.refreshStatus();
          if (this.imageMapOpen) {
            void this.loadImageMap(true);
          }
        }
      });
    } catch {
      this._listenersBound = false;
    }
  }

  async refreshStatus(): Promise<SemanticStatus | null> {
    await this.ensureListeners();
    this.statusLoading = true;
    try {
      const next = await semanticStatus();
      this.status = next;
      return next;
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      return null;
    } finally {
      this.statusLoading = false;
    }
  }

  async downloadModel(): Promise<boolean> {
    await this.ensureListeners();
    this.downloading = true;
    this.error = null;
    this.downloadProgress = {
      file: "",
      downloaded: 0,
      total: 155_008_455,
      percent: 0,
      done: false,
    };
    try {
      await semanticDownloadModel();
      await this.refreshStatus();
      return true;
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
      return false;
    } finally {
      this.downloading = false;
    }
  }

  async startIndex(): Promise<void> {
    await this.ensureListeners();
    this.error = null;
    try {
      await semanticStartIndex();
      await this.refreshStatus();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  async cancelIndex(): Promise<void> {
    try {
      await semanticCancelIndex();
      await this.refreshStatus();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  setSearchMode(mode: GallerySearchMode) {
    this.searchMode = mode;
    if (mode === "text" && this.activeQueryKind === "text") {
      this.clearResults();
    }
    if (mode === "semantic") {
      void this.refreshStatus();
    }
  }

  clearResults() {
    this._searchToken += 1;
    this.resultsActive = false;
    this.searching = false;
    this.error = null;
    this.activeQueryLabel = null;
    this.activeQueryKind = null;
    this.activeQueryFilename = null;
    this.activeQueryPreviewUrl = null;
    this.matches = [];
    this.scoreByKey = new Map();
  }

  private async _runSearch(
    kind: "text" | "gallery" | "upload",
    label: string,
    filename: string | null,
    previewUrl: string | null,
    runner: (token: number) => Promise<SemanticMatch[] | null>,
  ): Promise<void> {
    await this.ensureListeners();
    const st = this.status ?? (await this.refreshStatus());
    if (st && !st.model_installed) {
      this.searchMode = "semantic";
      return;
    }
    const token = ++this._searchToken;
    this.searching = true;
    this.error = null;
    this.activeQueryKind = kind;
    this.activeQueryLabel = label;
    this.activeQueryFilename = filename;
    this.activeQueryPreviewUrl = previewUrl;
    try {
      const hits = await runner(token);
      if (!hits || token !== this._searchToken) return;
      this.matches = hits;
      const map = new Map<string, number>();
      for (const h of hits) {
        const key = outputImageSemanticKey({ filename: h.path, gallery_filename: h.path });
        const prev = map.get(key);
        if (prev === undefined || h.score > prev) map.set(key, h.score);
      }
      this.scoreByKey = map;
      this.resultsActive = true;
    } catch (e) {
      if (token !== this._searchToken) return;
      this.error = e instanceof Error ? e.message : String(e);
      void this.refreshStatus();
    } finally {
      if (token === this._searchToken) {
        this.searching = false;
      }
    }
  }

  async searchText(query: string, limit?: number): Promise<void> {
    const trimmed = query.trim();
    if (!trimmed) {
      if (this.activeQueryKind === "text") {
        this.clearResults();
      }
      return;
    }
    await this._runSearch("text", trimmed, null, null, () => semanticSearchText(trimmed, limit));
  }

  async searchSimilarGalleryImage(image: OutputImage, limit?: number): Promise<void> {
    const key = image.gallery_filename ?? image.filename;
    if (!key) return;
    await this._runSearch("gallery", image.filename, key, image.thumbnailUrl ?? null, () =>
      semanticSearchImage({ galleryPath: key, limit }),
    );
  }

  async searchSimilarUploadedFile(file: File, limit?: number): Promise<void> {
    await this._runSearch("upload", file.name, null, null, async (token) => {
      const dataUrl = await new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
        reader.onerror = () => reject(reader.error ?? new Error("Failed to read file"));
        reader.readAsDataURL(file);
      });
      if (token !== this._searchToken) return null;
      this.activeQueryPreviewUrl = dataUrl;
      return semanticSearchImage({ imageBase64: dataUrl, limit });
    });
  }

  filterAndRank(images: OutputImage[]): OutputImage[] {
    if (!this.resultsActive) return images;
    return applySemanticScores(images, this.matches).filtered;
  }

  scoreFor(image: Pick<OutputImage, "filename" | "gallery_filename">): number | null {
    if (!this.resultsActive) return null;
    return this.scoreByKey.get(outputImageSemanticKey(image)) ?? null;
  }

  async loadImageMap(force = false): Promise<void> {
    const currentIndexed = this.status?.indexed_count ?? -1;
    if (
      !force &&
      this.imageMap &&
      currentIndexed >= 0 &&
      currentIndexed === this._lastLoadedIndexedCount
    ) {
      return;
    }
    this.imageMapLoading = true;
    this.imageMapError = null;
    try {
      const map = await semanticImageMap();
      this.imageMap = map;
      this._lastLoadedIndexedCount = map.points.length;
    } catch (e) {
      this.imageMapError = e instanceof Error ? e.message : String(e);
    } finally {
      this.imageMapLoading = false;
    }
  }

  async openImageMap(): Promise<void> {
    this.imageMapOpen = true;
    const st = await this.refreshStatus();
    if (st?.model_installed && st.indexed_count > 0) {
      await this.loadImageMap(true);
    }
  }

  closeImageMap(): void {
    this.imageMapOpen = false;
  }
}

export const semantic = new SemanticStore();
