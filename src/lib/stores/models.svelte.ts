import {
  detectH3VideoLoras,
  getConfig,
  getModels,
  getSamplers,
  getEmbeddings,
  getGpuWorkers,
  listModelFiles,
} from "../utils/api.js";
import type { GpuWorkerStatus } from "../types/index.js";
import { localOnlyModels } from "../utils/modelAvailability.js";

class ModelsStore {
  checkpoints = $state<string[]>([]);
  vaes = $state<string[]>([]);
  loras = $state<string[]>([]);
  /** The entries of `loras` that are MiniMax H3 video LoRAs (header-checked). */
  h3VideoLoras = $state<string[]>([]);
  samplers = $state<string[]>([]);
  schedulers = $state<string[]>([]);
  embeddings = $state<string[]>([]);
  upscaleModels = $state<string[]>([]);
  diffusionModels = $state<string[]>([]);
  textEncoders = $state<string[]>([]);
  controlnetModels = $state<string[]>([]);
  ultralyticsModels = $state<string[]>([]);
  /** ModelPatchLoader weights (`models/model_patches/`), e.g. Anima LLLite. */
  modelPatches = $state<string[]>([]);
  /** Optical flow models (`models/optical_flow/`), e.g. RAFT for VideoDeflicker. */
  opticalFlowModels = $state<string[]>([]);
  /** Spatial latent upscalers (`models/latent_upscale_models/`), e.g. LTX-2.5 x2 upscaler. */
  latentUpscaleModels = $state<string[]>([]);
  /** Audio encoders (`models/audio_encoders/`), e.g. wav2vec2 for Wan 2.2 S2V. */
  audioEncoders = $state<string[]>([]);
  loading = $state(false);
  remote = $state(false);
  serverUrl = $state("");
  workers = $state<GpuWorkerStatus[]>([]);
  activeWorkerId = $state<number | null>(null);
  cacheScope = $state("");
  serverModels = $state<Record<string, string[]>>({});
  localOnly = $state<Record<string, string[]>>({});
  /**
   * Whether ComfyUI answered the last model list request: null before the
   * first answer, false while it is unreachable (starting, restarting after a
   * node install or an update, or stopped). Until it is true the lists above
   * are empty because nothing was asked, not because nothing is installed, so
   * the model picker shows a waiting state instead of offering downloads.
   */
  reachable = $state<boolean | null>(null);
  private refreshId = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private retryAttempt = 0;

  private clearInventory() {
    this.serverModels = {};
    this.localOnly = {};
    this.checkpoints = [];
    this.vaes = [];
    this.loras = [];
    this.h3VideoLoras = [];
    this.embeddings = [];
    this.upscaleModels = [];
    this.diffusionModels = [];
    this.textEncoders = [];
    this.controlnetModels = [];
    this.ultralyticsModels = [];
    this.modelPatches = [];
    this.opticalFlowModels = [];
    this.latentUpscaleModels = [];
    this.audioEncoders = [];
    this.samplers = [];
    this.schedulers = [];
  }

  /**
   * LoRAs for the image model: everything except the H3 video LoRAs. MiniMax-H3-Image
   * shares the H3 DiT, so its LoRAs (pDMD 2-step among them) can't be told apart
   * from video ones and it keeps the whole list.
   */
  imageLorasFor(family: string): string[] {
    if (this.h3VideoLoras.length === 0 || family.startsWith("minimaxh3image")) return this.loras;
    const video = new Set(this.h3VideoLoras);
    return this.loras.filter((name) => !video.has(name));
  }

  /**
   * Sort the LoRA list into image and H3 video LoRAs. Runs after the list is
   * shown rather than before: it reads every LoRA's header, and a picker that
   * briefly lists an H3 LoRA among the image ones is better than a late list.
   */
  private async classifyLoras(
    refreshId: number,
    loras: string[],
    workerId: number | null,
  ) {
    try {
      const video = loras.length > 0 ? await detectH3VideoLoras(loras, workerId) : [];
      if (refreshId === this.refreshId) this.h3VideoLoras = video;
    } catch (e) {
      console.warn("ModelsStore: H3 LoRA detection failed:", e);
    }
  }

  /** Enabled workers currently registered with the backend. */
  get enabledWorkers(): GpuWorkerStatus[] {
    return this.workers.filter((w) => w.status !== "disabled");
  }

  /** Show the Target GPU selector only when at least one remote/on-demand worker is enabled. */
  get hasSelectableWorkers(): boolean {
    return this.enabledWorkers.some((w) => w.on_demand || w.is_remote);
  }

  /** Whether any enabled local (non-remote) worker exists for "Auto (Local)" routing. */
  get hasLocalWorker(): boolean {
    return this.enabledWorkers.some((w) => !w.is_remote);
  }

  async refreshWorkers(): Promise<GpuWorkerStatus[]> {
    try {
      const next = await getGpuWorkers();
      this.workers = next;
      return next;
    } catch {
      return this.workers;
    }
  }

  /** True once ComfyUI has listed its models since it was last unreachable. */
  get inventoryReady(): boolean {
    return this.reachable === true;
  }

  /**
   * Try again a few times after a failed refresh, backing off from 5 s to a
   * minute. A ComfyUI restart that emits no ready event (or one missed while
   * the app was busy) would otherwise leave the picker empty until the user
   * restarts the app.
   */
  private scheduleRetry() {
    if (this.retryTimer || this.retryAttempt >= 6) return;
    const delay = Math.min(60_000, 5_000 * 2 ** this.retryAttempt);
    this.retryAttempt += 1;
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      void this.refresh();
    }, delay);
  }

  private clearRetry() {
    if (this.retryTimer) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    this.retryAttempt = 0;
  }

  async refresh(workerId?: number | null): Promise<boolean> {
    const refreshId = ++this.refreshId;
    const targetWorkerId = workerId !== undefined ? workerId : this.activeWorkerId;
    this.activeWorkerId = targetWorkerId;
    this.loading = true;
    try {
      const [config, workersList] = await Promise.all([
        getConfig(),
        getGpuWorkers().catch(() => this.workers),
      ]);
      if (refreshId !== this.refreshId) return false;
      this.workers = workersList;
      const selectedWorker =
        targetWorkerId != null
          ? workersList.find((w) => w.id === targetWorkerId) ?? null
          : null;
      const cacheScope = JSON.stringify([
        config.server_url,
        config.comfyui_path,
        config.extra_model_paths,
        targetWorkerId,
        selectedWorker?.remote_url ?? "",
      ]);
      if (this.cacheScope !== cacheScope) {
        // Another server, worker, or folder: nothing is known about it until it answers.
        this.clearInventory();
        this.reachable = null;
      }
      this.remote = config.server_mode === "remote" || Boolean(selectedWorker?.is_remote);
      this.serverUrl = selectedWorker?.remote_url ?? config.server_url;
      this.cacheScope = cacheScope;
      console.log("ModelsStore: fetching models...");
      // Text encoders may live in either `text_encoders/` (modern split-file
      // layout) or `clip/` (legacy ComfyUI / Forge layout). Fetch both and
      // merge so the picker doesn't miss encoders in the legacy directory
      // (e.g. `qwen_3_8b_fp4mixed.safetensors` placed under `clip/`).
      // ComfyUI lists only its standard weight extensions per folder, so .gguf
      // files are invisible under `diffusion_models`/`text_encoders`. The
      // ComfyUI-GGUF pack exposes them as `unet_gguf`/`clip_gguf` (same folders,
      // same relative names); those categories 404 when the pack is missing.
      const [checkpoints, vaes, loras, samplerInfo, embeddings, upscaleModels, diffusionModels, unetModels, ggufDiffusionModels, textEncoders, clipEncoders, ggufEncoders, controlnetModels, ultralyticsModels, modelPatches, opticalFlowModels, latentUpscaleModels, audioEncoders] =
        await Promise.all([
          getModels("checkpoints", targetWorkerId),
          getModels("vae", targetWorkerId),
          getModels("loras", targetWorkerId),
          getSamplers(targetWorkerId),
          getEmbeddings(targetWorkerId),
          getModels("upscale_models", targetWorkerId),
          getModels("diffusion_models", targetWorkerId).catch(() => [] as string[]),
          getModels("unet", targetWorkerId).catch(() => [] as string[]),
          getModels("unet_gguf", targetWorkerId).catch(() => [] as string[]),
          getModels("text_encoders", targetWorkerId).catch(() => [] as string[]),
          getModels("clip", targetWorkerId).catch(() => [] as string[]),
          getModels("clip_gguf", targetWorkerId).catch(() => [] as string[]),
          getModels("controlnet", targetWorkerId).catch(() => [] as string[]),
          getModels("ultralytics", targetWorkerId).catch(() => [] as string[]),
          getModels("model_patches", targetWorkerId).catch(() => [] as string[]),
          getModels("optical_flow", targetWorkerId).catch(() => [] as string[]),
          getModels("latent_upscale_models", targetWorkerId).catch(() => [] as string[]),
          getModels("audio_encoders", targetWorkerId).catch(() => [] as string[]),
        ]);

      console.log("ModelsStore: got checkpoints:", checkpoints);
      console.log("ModelsStore: got samplers:", samplerInfo);

      const mergedEncoders = Array.from(new Set([...(textEncoders ?? []), ...(clipEncoders ?? []), ...(ggufEncoders ?? [])]));
      const mergedDiffusionModels = Array.from(new Set([...(diffusionModels ?? []), ...(unetModels ?? []), ...(ggufDiffusionModels ?? [])]));
      const inventory: Record<string, string[]> = {
        checkpoints: checkpoints ?? [], vae: vaes ?? [], loras: loras ?? [],
        embeddings: embeddings ?? [], upscale_models: upscaleModels ?? [],
        diffusion_models: mergedDiffusionModels, unet: mergedDiffusionModels,
        text_encoders: mergedEncoders, clip: mergedEncoders,
        controlnet: controlnetModels ?? [], ultralytics: ultralyticsModels ?? [],
        model_patches: modelPatches ?? [],
        optical_flow: opticalFlowModels ?? [],
        latent_upscale_models: latentUpscaleModels ?? [],
        audio_encoders: audioEncoders ?? [],
      };
      const localOnly = this.remote
        ? {}
        : Object.fromEntries(await Promise.all(
            Object.entries(inventory).map(async ([category, available]) => {
              const disk = await listModelFiles(category).catch(() => []);
              return [category, localOnlyModels(disk.map((file) => file.filename), available)];
            }),
          ));
      if (refreshId !== this.refreshId) return false;
      this.serverModels = inventory;
      this.localOnly = localOnly;
      this.checkpoints = inventory.checkpoints;
      this.vaes = inventory.vae;
      this.loras = inventory.loras;
      void this.classifyLoras(refreshId, inventory.loras, targetWorkerId);
      this.embeddings = inventory.embeddings;
      this.upscaleModels = inventory.upscale_models;
      this.diffusionModels = mergedDiffusionModels;
      this.textEncoders = mergedEncoders;
      this.controlnetModels = inventory.controlnet;
      this.ultralyticsModels = inventory.ultralytics;
      this.modelPatches = inventory.model_patches;
      this.opticalFlowModels = inventory.optical_flow;
      this.latentUpscaleModels = inventory.latent_upscale_models;
      this.audioEncoders = inventory.audio_encoders;
      this.samplers = samplerInfo.samplers;
      this.schedulers = samplerInfo.schedulers;
      this.reachable = true;
      this.clearRetry();
      return true;
    } catch (e) {
      console.error("Failed to refresh models:", e);
      if (refreshId === this.refreshId) {
        this.clearInventory();
        this.reachable = false;
        this.scheduleRetry();
      }
      return false;
    } finally {
      if (refreshId === this.refreshId) this.loading = false;
    }
  }
}

export const models = new ModelsStore();
