import { ipcListen } from "../utils/ipc.js";
import { cancelDownload } from "../utils/api.js";

export interface DownloadEntry {
  filename: string;
  downloaded: number;
  total: number;
  done: boolean;
  /** Bytes per second */
  speed: number;
}

class DownloadsStore {
  /** Currently active downloads, keyed by filename */
  active = $state<Map<string, DownloadEntry>>(new Map());

  /** Speed tracking: previous downloaded bytes and timestamp per file */
  private speedTracker = new Map<string, { bytes: number; time: number }>();

  /** Optional remote worker id mapped by active download filename */
  private workerIds = new Map<string, number>();

  /** Track that a download was dispatched to a specific worker so cancellation forwards cleanly. */
  trackRemoteDownload(filename: string, workerId: number | null | undefined) {
    if (workerId != null) {
      this.workerIds.set(filename, workerId);
    } else {
      this.workerIds.delete(filename);
    }
  }

  /** Whether any download is in progress */
  get hasActive(): boolean {
    return this.active.size > 0;
  }

  /** Whether a cancel request is pending for this filename (UI shows a spinner/disabled state) */
  cancelling = $state<Set<string>>(new Set());

  /** Ask the backend to cancel an in-progress download. The backend deletes the
   *  partial file and emits a final `done` progress event, which clears the row. */
  async cancel(filename: string) {
    this.cancelling = new Set(this.cancelling.add(filename));
    const workerId = this.workerIds.get(filename) ?? null;
    try {
      await cancelDownload(filename, workerId);
    } catch (e) {
      console.error("Failed to cancel download:", e);
      this.cancelling.delete(filename);
      this.cancelling = new Set(this.cancelling);
    }
  }

  /** Start listening for download:progress events from the backend */
  async init() {
    await ipcListen("download:progress", (event: any) => {
      const data = event.payload as {
        filename: string;
        downloaded: number;
        total: number;
        done: boolean;
      };

      if (data.done) {
        this.speedTracker.delete(data.filename);
        this.workerIds.delete(data.filename);
        const entry: DownloadEntry = { ...data, speed: 0 };
        this.active = new Map(this.active.set(data.filename, entry));
        if (this.cancelling.delete(data.filename)) {
          this.cancelling = new Set(this.cancelling);
        }
        setTimeout(() => {
          this.active.delete(data.filename);
          this.active = new Map(this.active);
        }, 2000);
      } else {
        const now = performance.now();
        const prev = this.speedTracker.get(data.filename);
        let speed = 0;
        if (prev) {
          const elapsed = (now - prev.time) / 1000;
          if (elapsed > 0.1) {
            speed = (data.downloaded - prev.bytes) / elapsed;
            this.speedTracker.set(data.filename, { bytes: data.downloaded, time: now });
          } else {
            // Too soon, keep previous speed
            speed = this.active.get(data.filename)?.speed ?? 0;
          }
        } else {
          this.speedTracker.set(data.filename, { bytes: data.downloaded, time: now });
        }
        const entry: DownloadEntry = { ...data, speed };
        this.active = new Map(this.active.set(data.filename, entry));
      }
    });
  }
}

export const downloads = new DownloadsStore();
