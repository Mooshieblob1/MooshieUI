<script lang="ts">
  import { onMount } from "svelte";
  import { ipcListen } from "../../utils/ipc.js";
  import {
    downloadModel,
    getCivitaiModel,
    getConfig,
    getModelInstallDirs,
    listCivitaiArchitectures,
    resolveDownloadFilename,
    searchCivitaiModels,
    updateConfig,
    type ModelInstallDir,
    type CivitaiModel,
    type CivitaiModelFile,
    type CivitaiModelType,
    type CivitaiPeriod,
    type CivitaiSort,
    type CivitaiFileFormat,
  } from "../../utils/api.js";
  import { models } from "../../stores/models.svelte.js";
  import { downloads } from "../../stores/downloads.svelte.js";
  import { modelRequests } from "../../stores/modelRequests.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { keyEnv, isEnvRef, toStoredKey } from "../../stores/keyEnv.svelte.js";
  import KeyEnvToggle from "../settings/KeyEnvToggle.svelte";
  import { showError } from "../../stores/errorModal.svelte.js";
  import { portal } from "../../utils/portal.js";
  import { sortCivitaiModels } from "../../utils/civitaiSort.js";
  import { KREA2_EDIT_LORAS } from "../../utils/krea2Edit.js";
  import { civitaiModelPageUrl, isCivitaiPageHost, isMatureCivitaiModel } from "../../utils/civitaiUrl.js";
  import HfBrowserTab from "./HfBrowserTab.svelte";
  import Skeleton from "../ui/Skeleton.svelte";

  const CIVITAI_API_KEY_KEY = "mooshieui.civitai.apiKey.v1";
  const CIVITAI_COLUMNS_KEY = "mooshieui.civitai.columns.v1";
  const CIVITAI_ARCH_CACHE_KEY = "mooshieui.civitai.architectures.v2";
  const CIVITAI_ARCH_CACHE_MAX_AGE_MS = 1000 * 60 * 60 * 12;
  const ARCHITECTURE_LOAD_TIMEOUT_MS = 12000;
  const MODEL_FILE_EXTENSIONS = [
    ".safetensors",
    ".ckpt",
    ".pt",
    ".pth",
    ".bin",
    ".gguf",
    ".onnx",
    ".sft",
    ".pkl",
    ".pickle",
    ".npz",
  ];

  const modelTypes = $derived<Array<{ value: CivitaiModelType | ""; label: string }>>([
    { value: "", label: locale.t("modelhub.filter.all_types") },
    { value: "Checkpoint", label: locale.t("modelhub.filter.checkpoint") },
    { value: "LORA", label: locale.t("modelhub.filter.lora") },
    { value: "Controlnet", label: locale.t("modelhub.filter.controlnet") },
    { value: "Upscaler", label: locale.t("modelhub.filter.upscaler") },
    { value: "VAE", label: locale.t("modelhub.filter.vae") },
    { value: "TextualInversion", label: locale.t("modelhub.filter.textual_inversion") },
  ]);

  const sortOptions = $derived<Array<{ value: CivitaiSort; label: string }>>([
    { value: "Highest Rated", label: locale.t("modelhub.sort.highest_rated") },
    { value: "Most Downloaded", label: locale.t("modelhub.sort.most_downloaded") },
    { value: "Newest", label: locale.t("modelhub.sort.newest") },
  ]);

  const periodOptions = $derived<Array<{ value: CivitaiPeriod; label: string }>>([
    { value: "AllTime", label: locale.t("modelhub.period.all_time") },
    { value: "Month", label: locale.t("modelhub.period.month") },
    { value: "Week", label: locale.t("modelhub.period.week") },
    { value: "Day", label: locale.t("modelhub.period.day") },
  ]);

  const architectureOptions = $state<Array<{ value: string; label: string }>>([
    { value: "", label: locale.t("modelhub.architecture.all_base") },
  ]);

  const fileFormatOptions = $derived<Array<{ value: CivitaiFileFormat | ""; label: string }>>([
    { value: "", label: locale.t("modelhub.format.all") },
    { value: "SafeTensor", label: locale.t("modelhub.format.safetensor") },
    { value: "PickleTensor", label: locale.t("modelhub.format.pickletensor") },
    { value: "GGUF", label: locale.t("modelhub.format.gguf") },
    { value: "Diffusers", label: locale.t("modelhub.format.diffusers") },
    { value: "Core ML", label: locale.t("modelhub.format.core_ml") },
    { value: "ONNX", label: locale.t("modelhub.format.onnx") },
    { value: "Other", label: locale.t("modelhub.format.other") },
  ]);

  // Note: CivitAI public API does not support a "status" query parameter.
  // The filter was removed because it had no effect on search results.

  const categoryOptions = $derived([
    { value: "checkpoints", label: locale.t("modelhub.filter.checkpoint") },
    { value: "diffusion_models", label: locale.t("generation.model.diffusion_model") },
    { value: "loras", label: locale.t("modelhub.filter.lora") },
    { value: "upscale_models", label: locale.t("modelhub.filter.upscaler") },
    { value: "vae", label: locale.t("modelhub.filter.vae") },
    { value: "controlnet", label: locale.t("modelhub.filter.controlnet") },
    { value: "embeddings", label: locale.t("modelhub.filter.textual_inversion") },
    { value: "text_encoders", label: locale.t("modelhub.filter.text_encoder") },
  ]);

  interface HfQuickLink {
    label: string;
    url: string;
    filename: string;
    category: string;
    sha256?: string;
  }

  const hfQuickLinks: readonly HfQuickLink[] = [
    {
      label: "SDXL Base 1.0",
      url: "https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0/resolve/main/sd_xl_base_1.0.safetensors",
      filename: "sd_xl_base_1.0.safetensors",
      category: "checkpoints",
    },
    {
      label: "OmniSR X2",
      url: "https://huggingface.co/Acly/Omni-SR/resolve/main/OmniSR_X2_DIV2K.safetensors",
      filename: "OmniSR_X2_DIV2K.safetensors",
      category: "upscale_models",
    },
    {
      label: "OmniSR X4",
      url: "https://huggingface.co/Acly/Omni-SR/resolve/main/OmniSR_X4_DIV2K.safetensors",
      filename: "OmniSR_X4_DIV2K.safetensors",
      category: "upscale_models",
    },
    {
      label: "Flux.2 Klein 4B FP8",
      url: "https://huggingface.co/black-forest-labs/FLUX.2-klein-4b-fp8/resolve/main/flux-2-klein-4b-fp8.safetensors",
      filename: "flux-2-klein-4b-fp8.safetensors",
      category: "diffusion_models",
    },
    {
      label: "Flux.2 Klein 4B Base FP8",
      url: "https://huggingface.co/black-forest-labs/FLUX.2-klein-base-4b-fp8/resolve/main/flux-2-klein-base-4b-fp8.safetensors",
      filename: "flux-2-klein-base-4b-fp8.safetensors",
      category: "diffusion_models",
    },
    {
      // Gated: needs an HF_TOKEN that has accepted the FLUX Non-Commercial License.
      label: "Flux.2 Klein 9B FP8 (HF access)",
      url: "https://huggingface.co/black-forest-labs/FLUX.2-klein-9b-fp8/resolve/main/flux-2-klein-9b-fp8.safetensors",
      filename: "flux-2-klein-9b-fp8.safetensors",
      category: "diffusion_models",
    },
    {
      label: "Flux.2 Klein 9B KV FP8 (HF access)",
      url: "https://huggingface.co/black-forest-labs/FLUX.2-klein-9b-kv-fp8/resolve/main/flux-2-klein-9b-kv-fp8.safetensors",
      filename: "flux-2-klein-9b-kv-fp8.safetensors",
      category: "diffusion_models",
    },
    {
      label: "Qwen3 8B FP8 (Flux.2 Klein 9B)",
      url: "https://huggingface.co/Comfy-Org/flux2-klein-9B/resolve/main/split_files/text_encoders/qwen_3_8b_fp8mixed.safetensors",
      filename: "qwen_3_8b_fp8mixed.safetensors",
      category: "text_encoders",
    },
    {
      // Gated: needs an HF_TOKEN that has accepted the FLUX Kommunity License.
      label: "FLUX 3 Klein INT8 (HF access)",
      url: "https://huggingface.co/black-forest-labs/flux-3-image-klein-comfy/resolve/main/diffusion_models/flux3-image-klein-int8-convrot.safetensors",
      filename: "flux3-image-klein-int8-convrot.safetensors",
      category: "diffusion_models",
    },
    {
      label: "FLUX 3 Klein Base INT8 (HF access)",
      url: "https://huggingface.co/black-forest-labs/flux-3-image-klein-comfy/resolve/main/diffusion_models/flux3-image-klein-base-int8-convrot.safetensors",
      filename: "flux3-image-klein-base-int8-convrot.safetensors",
      category: "diffusion_models",
    },
    // Stable Cascade: pick stage C as the model; the model panel pairs it with
    // stage B on its own (the full checkpoint, or Lite stage B + stage A).
    {
      label: "Stable Cascade Stage C",
      url: "https://huggingface.co/stabilityai/stable-cascade/resolve/main/comfyui_checkpoints/stable_cascade_stage_c.safetensors",
      filename: "stable_cascade_stage_c.safetensors",
      category: "checkpoints",
    },
    {
      label: "Stable Cascade Stage B",
      url: "https://huggingface.co/stabilityai/stable-cascade/resolve/main/comfyui_checkpoints/stable_cascade_stage_b.safetensors",
      filename: "stable_cascade_stage_b.safetensors",
      category: "checkpoints",
    },
    {
      label: "Stable Cascade Lite Stage C",
      url: "https://huggingface.co/stabilityai/stable-cascade/resolve/main/stage_c_lite_bf16.safetensors",
      filename: "stable_cascade_stage_c_lite_bf16.safetensors",
      category: "diffusion_models",
    },
    {
      label: "Stable Cascade Lite Stage B",
      url: "https://huggingface.co/stabilityai/stable-cascade/resolve/main/stage_b_lite_bf16.safetensors",
      filename: "stable_cascade_stage_b_lite_bf16.safetensors",
      category: "diffusion_models",
    },
    {
      label: "Stable Cascade Stage A (VAE)",
      url: "https://huggingface.co/stabilityai/stable-cascade/resolve/main/stage_a.safetensors",
      filename: "stage_a.safetensors",
      category: "vae",
    },
    {
      label: "MOSS-Image INT8",
      url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/diffusion_models/moss_image_sft_int8_convrot.safetensors",
      filename: "moss_image_sft_int8_convrot.safetensors",
      category: "diffusion_models",
    },
    {
      label: "MOSS-Image Base INT8",
      url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/diffusion_models/moss_image_base_int8_convrot.safetensors",
      filename: "moss_image_base_int8_convrot.safetensors",
      category: "diffusion_models",
    },
    {
      label: "Qwen3.5 9B W4A8 (MOSS-Image)",
      url: "https://huggingface.co/Comfy-Org/MOSS-Image/resolve/main/text_encoders/qwen3.5_9b_w4a8_gptq.safetensors",
      filename: "qwen3.5_9b_w4a8_gptq.safetensors",
      category: "text_encoders",
    },
    {
      label: "Qwen3-VL 4B FP8 (Krea 2, FLUX 3 Klein)",
      url: "https://huggingface.co/Comfy-Org/Krea-2/resolve/main/text_encoders/qwen3vl_4b_fp8_scaled.safetensors",
      filename: "qwen3vl_4b_fp8_scaled.safetensors",
      category: "text_encoders",
    },
    // SD3 / SD3.5 split files. city96's GGUFs are ungated diffusion models;
    // Stability's own files need an HF_TOKEN that accepted their license. The
    // three encoders are Comfy-Org's ungated copies (TripleCLIPLoader).
    {
      label: "SD3.5 Large Turbo Q8 GGUF",
      url: "https://huggingface.co/city96/stable-diffusion-3.5-large-turbo-gguf/resolve/main/sd3.5_large_turbo-Q8_0.gguf",
      filename: "sd3.5_large_turbo-Q8_0.gguf",
      category: "diffusion_models",
    },
    {
      // Holds its own VAE, so it needs only the three encoders below.
      label: "SD3.5 Large Turbo (HF access)",
      url: "https://huggingface.co/stabilityai/stable-diffusion-3.5-large-turbo/resolve/main/sd3.5_large_turbo.safetensors",
      filename: "sd3.5_large_turbo.safetensors",
      category: "checkpoints",
    },
    {
      label: "SD3.5 Large Q8 GGUF",
      url: "https://huggingface.co/city96/stable-diffusion-3.5-large-gguf/resolve/main/sd3.5_large-Q8_0.gguf",
      filename: "sd3.5_large-Q8_0.gguf",
      category: "diffusion_models",
    },
    {
      label: "SD3.5 Medium Q8 GGUF",
      url: "https://huggingface.co/city96/stable-diffusion-3.5-medium-gguf/resolve/main/sd3.5_medium-Q8_0.gguf",
      filename: "sd3.5_medium-Q8_0.gguf",
      category: "diffusion_models",
    },
    {
      label: "CLIP-L (SD3)",
      url: "https://huggingface.co/Comfy-Org/stable-diffusion-3.5/resolve/main/text_encoders/clip_l.safetensors",
      filename: "clip_l.safetensors",
      category: "text_encoders",
    },
    {
      label: "CLIP-G (SD3)",
      url: "https://huggingface.co/Comfy-Org/stable-diffusion-3.5/resolve/main/text_encoders/clip_g.safetensors",
      filename: "clip_g.safetensors",
      category: "text_encoders",
    },
    {
      label: "T5-XXL FP8 (SD3)",
      url: "https://huggingface.co/Comfy-Org/stable-diffusion-3.5/resolve/main/text_encoders/t5xxl_fp8_e4m3fn_scaled.safetensors",
      filename: "t5xxl_fp8_e4m3fn_scaled.safetensors",
      category: "text_encoders",
    },
    {
      // Needed by the GGUFs above, which carry no VAE.
      label: "SD3.5 VAE (HF access)",
      url: "https://huggingface.co/stabilityai/stable-diffusion-3.5-large/resolve/main/vae/diffusion_pytorch_model.safetensors",
      filename: "sd3.5_vae.safetensors",
      category: "vae",
    },
    {
      label: "Krea 2 - Identity Edit V2 LoRA r128 (Image Edit)",
      url: KREA2_EDIT_LORAS.identity.url,
      filename: KREA2_EDIT_LORAS.identity.filename,
      category: "loras",
    },
    {
      label: "Krea 2 - General Edit V2 LoRA r128 (Image Edit)",
      url: KREA2_EDIT_LORAS.general.url,
      filename: KREA2_EDIT_LORAS.general.filename,
      category: "loras",
    },
    {
      label: "Krea 2 - Style Reference LoRA (Image Edit)",
      url: KREA2_EDIT_LORAS.style.url,
      filename: KREA2_EDIT_LORAS.style.filename,
      category: "loras",
    },
    {
      label: "Krea 2 - Wulver v0.5 FP8 (Turbo)",
      url: "https://huggingface.co/Vaelico/Wulver/resolve/main/Wulver_v0.5_fp8_e4m3fn.safetensors",
      filename: "Wulver_v0.5_fp8_e4m3fn.safetensors",
      category: "diffusion_models",
    },
    {
      label: "MiniMax-H3-Image - pDMD 2-step LoRA",
      url: "https://huggingface.co/akhaliq/minimax-h3-image-pdmd-2step/resolve/main/minimax_h3_pdmd_2nfe_comfyui.safetensors",
      filename: "minimax_h3_pdmd_2nfe_comfyui.safetensors",
      category: "loras",
      sha256: "5feaeef13df31f98f36364a95e7ce9e8ff0afd71570d1c53d7c3be599e3a0f22",
    },
  ];

  let source = $state<"civitai" | "huggingface" | "direct">("civitai");
  let civitaiColumns = $state(5);

  let query = $state("");
  let selectedType = $state<CivitaiModelType | "">("");
  let selectedArchitecture = $state("");
  let selectedFileFormat = $state<CivitaiFileFormat | "">("");
  let sort = $state<CivitaiSort>("Most Downloaded");
  let period = $state<CivitaiPeriod>("AllTime");
  let includeNsfw = $state(false);
  let page = $state(1);
  let nextCursor = $state<string | null>(null);
  let hasMore = $state(true);

  let apiKey = $state("");
  let apiKeyDraft = $state("");
  /** `null` until flipped, so the field opens in variable mode for a saved `env:NAME`. */
  let keyEnvChoice = $state<boolean | null>(null);
  const keyEnvMode = $derived(keyEnvChoice ?? isEnvRef(apiKey));
  /**
   * The key to send with a request. A saved `env:NAME` is only meaningful to
   * the backend's own config, which it falls back to when none is sent.
   */
  const clientKey = $derived(isEnvRef(apiKey) ? "" : apiKey.trim());
  let keySaved = $state(false);
  let keyRecommended = $state(false);
  let loadingArchitectures = $state(false);
  let refreshingArchitectures = $state(false);
  let architectureHydratedFromApi = $state(false);
  let architectureError = $state<string | null>(null);

  let loading = $state(false);
  let loadingMore = $state(false);
  let error = $state<string | null>(null);
  let items = $state<CivitaiModel[]>([]);
  let totalPages = $state(1);
  let totalItems = $state(0);
  let civitaiFailures = $state(0);
  // Bumped by each fresh search so a slower, older response can't overwrite it.
  let searchSeq = 0;

  let scrollHost = $state<HTMLDivElement | null>(null);
  let loadMoreSentinel = $state<HTMLDivElement | null>(null);

  let directUrl = $state("");
  let directFilename = $state("");
  let directCategory = $state("checkpoints");
  let directStatus = $state<string | null>(null);
  let directInstalling = $state(false);
  let lastInferredDirectFilename = "";
  let targetWorkerId = $state<number | null>(null);

  $effect(() => {
    if (targetWorkerId != null && !models.enabledWorkers.some((w) => w.id === targetWorkerId)) {
      targetWorkerId = models.hasLocalWorker ? null : (models.enabledWorkers[0]?.id ?? null);
    } else if (targetWorkerId == null && !models.hasLocalWorker && models.enabledWorkers.length > 0) {
      targetWorkerId = models.enabledWorkers[0].id;
    }
  });

  const selectedTargetWorker = $derived(
    targetWorkerId != null
      ? (models.workers.find((w) => w.id === targetWorkerId) ?? null)
      : null,
  );
  const targetIsRemote = $derived(Boolean(selectedTargetWorker?.is_remote));

  let filterDebounceTimer: ReturnType<typeof setTimeout> | null = null;
  let queryDebounceTimer: ReturnType<typeof setTimeout> | null = null;
  let initialSearchDone = $state(false);

  // Auto-search when dropdown/checkbox filters change (short debounce)
  $effect(() => {
    void selectedType;
    void selectedArchitecture;
    void selectedFileFormat;
    void sort;
    void period;
    void includeNsfw;

    if (!initialSearchDone) return;

    if (filterDebounceTimer) clearTimeout(filterDebounceTimer);
    filterDebounceTimer = setTimeout(() => {
      void runSearch();
    }, 150);
  });

  // Auto-search when query text changes (longer debounce for typing)
  $effect(() => {
    void query;

    if (!initialSearchDone) return;

    if (queryDebounceTimer) clearTimeout(queryDebounceTimer);
    queryDebounceTimer = setTimeout(() => {
      void runSearch();
    }, 500);
  });

  let downloading = $state<Record<string, { downloaded: number; total: number }>>({});
  let failedPreviewUrls = $state<Record<string, true>>({});
  let expandedCards = $state<Record<number, boolean>>({});
  let selectedModel = $state<CivitaiModel | null>(null);

  // Directory picker state for multi-directory installs
  let dirPickerOpen = $state(false);
  let dirPickerDirs = $state<ModelInstallDir[]>([]);
  let dirPickerResolve = $state<((dir: string | null) => void) | null>(null);

  /** Resolves to the chosen install dir path, or null if cancelled.
   *  Shows a picker only when multiple directories are available. */
  async function pickInstallDir(category: string): Promise<string | null> {
    const dirs = await getModelInstallDirs(category);
    if (dirs.length <= 1) {
      return dirs[0]?.path ?? null;
    }
    return new Promise((resolve) => {
      dirPickerDirs = dirs;
      dirPickerOpen = true;
      dirPickerResolve = resolve;
    });
  }

  function confirmDirPick(path: string | null) {
    dirPickerOpen = false;
    dirPickerResolve?.(path);
    dirPickerResolve = null;
  }

  // Virtual scrolling state
  let gridContainerRef = $state<HTMLDivElement | null>(null);
  let scrollY = $state(0);
  let viewportH = $state(800);
  let gridW = $state(0);
  let gridOffsetY = $state(0);
  const VGAP = 12; // gap-3 = 0.75rem = 12px
  const VBUFFER = 3; // extra rows above/below viewport

  const rowH = $derived.by(() => {
    if (!gridW || !civitaiColumns) return 280;
    const cardW = (gridW - VGAP * (civitaiColumns - 1)) / civitaiColumns;
    return cardW * (4 / 3) + VGAP;
  });
  const totalRows = $derived(Math.ceil(items.length / civitaiColumns));
  const firstRow = $derived.by(() => {
    const relScroll = scrollY - gridOffsetY;
    return Math.max(0, Math.floor(relScroll / rowH) - VBUFFER);
  });
  const lastRow = $derived.by(() => {
    const relScroll = scrollY - gridOffsetY;
    return Math.min(totalRows, Math.ceil((relScroll + viewportH) / rowH) + VBUFFER);
  });
  const visibleItems = $derived(items.slice(firstRow * civitaiColumns, lastRow * civitaiColumns));
  const topPad = $derived(firstRow * rowH);
  const botPad = $derived(Math.max(0, (totalRows - lastRow) * rowH));

  let rafPending = false;
  function handleScroll() {
    if (rafPending) return;
    rafPending = true;
    requestAnimationFrame(() => {
      if (scrollHost) {
        scrollY = scrollHost.scrollTop;
        viewportH = scrollHost.clientHeight;
      }
      rafPending = false;
    });
  }

  // Measure grid container width and offset relative to scrollHost
  $effect(() => {
    if (!gridContainerRef || !scrollHost) return;
    const ro = new ResizeObserver(() => {
      if (gridContainerRef) {
        gridW = gridContainerRef.clientWidth;
        // Compute offset relative to scroll container
        let offset = 0;
        let el: HTMLElement | null = gridContainerRef;
        while (el && el !== scrollHost) {
          offset += el.offsetTop;
          el = el.offsetParent as HTMLElement | null;
        }
        gridOffsetY = offset;
      }
    });
    ro.observe(gridContainerRef);
    ro.observe(scrollHost);
    return () => ro.disconnect();
  });

  // Reactively set up IntersectionObserver for infinite scroll whenever the sentinel element changes
  $effect(() => {
    const sentinel = loadMoreSentinel;
    const root = scrollHost;
    if (!sentinel || !root) return;

    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          void loadNextPage();
        }
      },
      {
        root,
        rootMargin: "400px 0px",
        threshold: 0,
      },
    );
    observer.observe(sentinel);
    return () => observer.disconnect();
  });

  function formatCount(value: number | undefined): string {
    return new Intl.NumberFormat().format(value ?? 0);
  }

  function formatPercent(downloaded: number, total: number): number {
    if (total <= 0) return 0;
    return Math.max(0, Math.min(100, Math.round((downloaded / total) * 100)));
  }

  function mapCivitaiTypeToCategory(type: string): string | null {
    if (type === "Checkpoint") return "checkpoints";
    if (type === "LORA") return "loras";
    if (type === "Upscaler") return "upscale_models";
    if (type === "VAE") return "vae";
    if (type === "Controlnet") return "controlnet";
    if (type === "TextualInversion") return "embeddings";
    return null;
  }

  function withToken(downloadUrl: string): string {
    const trimmed = clientKey;
    if (!trimmed) return downloadUrl;
    try {
      const url = new URL(downloadUrl);
      if (!url.searchParams.get("token")) {
        url.searchParams.set("token", trimmed);
      }
      return url.toString();
    } catch {
      return downloadUrl;
    }
  }

  function safeFilenameCandidate(value: string | null | undefined): string | null {
    const trimmed = value?.trim().replace(/^['"]|['"]$/g, "") ?? "";
    if (!trimmed || trimmed === "." || trimmed === "..") return null;
    if (trimmed.includes("/") || trimmed.includes("\\") || trimmed.includes("\0")) return null;
    return trimmed;
  }

  function decodeFilenameCandidate(value: string): string | null {
    try {
      return safeFilenameCandidate(decodeURIComponent(value));
    } catch {
      return safeFilenameCandidate(value);
    }
  }

  function modelFileExtension(filename: string | null | undefined): string | null {
    const lower = filename?.toLowerCase() ?? "";
    return MODEL_FILE_EXTENSIONS.find((extension) => lower.endsWith(extension)) ?? null;
  }

  function filenameFromContentDisposition(value: string | null): string | null {
    if (!value) return null;
    const utf8Match = value.match(/filename\*=UTF-8''([^;]+)/i);
    if (utf8Match?.[1]) {
      return decodeFilenameCandidate(utf8Match[1]);
    }

    const quotedMatch = value.match(/filename="([^"]+)"/i);
    if (quotedMatch?.[1]) return safeFilenameCandidate(quotedMatch[1]);

    const plainMatch = value.match(/filename=([^;]+)/i);
    return safeFilenameCandidate(plainMatch?.[1]);
  }

  function inferDirectFilenameFromUrl(value: string): string | null {
    try {
      const parsed = new URL(value.trim());
      const dispositionFilename = filenameFromContentDisposition(
        parsed.searchParams.get("response-content-disposition"),
      );
      if (dispositionFilename && modelFileExtension(dispositionFilename)) {
        return dispositionFilename;
      }

      for (const key of ["filename", "file", "name"]) {
        const candidate = safeFilenameCandidate(parsed.searchParams.get(key));
        if (candidate && modelFileExtension(candidate)) return candidate;
      }

      const segments = parsed.pathname.split("/").filter(Boolean).reverse();
      for (const segment of segments) {
        const candidate = decodeFilenameCandidate(segment);
        if (candidate && modelFileExtension(candidate)) return candidate;
      }
    } catch {
      return null;
    }

    return null;
  }

  function filenameWithOriginalExtension(filename: string, originalFilename: string | null): string | null {
    const safeFilename = safeFilenameCandidate(filename);
    if (!safeFilename) return null;

    const originalExtension = modelFileExtension(originalFilename);
    if (!originalExtension || modelFileExtension(safeFilename)) return safeFilename;
    return `${safeFilename.replace(/\.+$/, "")}${originalExtension}`;
  }

  /** Rewrite a HuggingFace file-page URL (…/blob/…) to its direct-download form
   *  (…/resolve/…). A page URL like huggingface.co/owner/repo has no /blob/ segment
   *  and is returned unchanged, so the page-URL guard in installFromDirectUrl can
   *  still report it. Non-HuggingFace and already-direct URLs pass through untouched. */
  function normalizeHuggingFaceUrl(value: string): string {
    try {
      const parsed = new URL(value.trim());
      const isHuggingFace =
        parsed.hostname === "huggingface.co" || parsed.hostname.endsWith(".huggingface.co");
      if (isHuggingFace && parsed.pathname.includes("/blob/")) {
        parsed.pathname = parsed.pathname.replace("/blob/", "/resolve/");
        return parsed.toString();
      }
    } catch {
      // Not a full URL yet — leave it alone.
    }
    return value;
  }

  function applyDirectUrlFilename(value: string) {
    const inferred = inferDirectFilenameFromUrl(value);
    if (!inferred) return;

    if (!directFilename.trim() || directFilename.trim() === lastInferredDirectFilename) {
      directFilename = inferred;
    }
    lastInferredDirectFilename = inferred;
  }

  // Guards the async server-side filename lookup: only the newest request may
  // write a result, and a pending debounce is cancelled when the URL changes.
  let directFilenameResolveToken = 0;
  let directFilenameResolveTimer: ReturnType<typeof setTimeout> | null = null;

  async function resolveDirectFilenameFromServer(value: string) {
    const trimmed = value.trim();
    if (!trimmed) return;
    let parsed: URL;
    try {
      parsed = new URL(trimmed);
    } catch {
      return; // Not a full URL yet — keep the URL-inferred guess.
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return;
    // CivitAI model page URLs get resolved through the API at install time;
    // asking the server for a filename here would just name the HTML page.
    if (parseCivitaiModelUrl(trimmed)) return;

    const token = ++directFilenameResolveToken;
    try {
      // Pass the raw URL: the backend attaches per-host auth (CivitAI key /
      // HF token) itself, so no token is leaked across hosts.
      const resolved = await resolveDownloadFilename(trimmed);
      if (token !== directFilenameResolveToken) return; // URL changed mid-flight.
      const candidate = safeFilenameCandidate(resolved);
      if (!candidate) return;
      // Only overwrite when the user has not typed their own filename.
      if (!directFilename.trim() || directFilename.trim() === lastInferredDirectFilename) {
        directFilename = candidate;
      }
      lastInferredDirectFilename = candidate;
    } catch {
      // Best-effort: keep the URL-inferred name on failure.
    }
  }

  function handleDirectUrlInput(event: Event) {
    const raw = (event.currentTarget as HTMLInputElement).value;
    // Auto-rewrite a HuggingFace file page (/blob/) to its direct-download URL
    // (/resolve/) so the field shows the URL that actually downloads.
    const value = normalizeHuggingFaceUrl(raw);
    if (value !== raw) directUrl = value;
    directStatus = null;
    applyDirectUrlFilename(value);
    // Debounce a server lookup that fills in names the URL itself does not carry
    // (e.g. CivitAI /api/download/models/{id} links).
    if (directFilenameResolveTimer) clearTimeout(directFilenameResolveTimer);
    directFilenameResolveTimer = setTimeout(() => {
      void resolveDirectFilenameFromServer(value);
    }, 600);
  }

  async function loadApiKey() {
    // The CivitAI key now lives in AppConfig (shared with Settings and the backend
    // lookup/download commands) instead of a separate localStorage copy.
    let saved = "";
    try {
      const cfg = await getConfig();
      saved = (cfg.civitai_api_key ?? "").trim();
      // One-time migration: older builds stored the key only in localStorage.
      // Skipped when the server reports a key this client is not shown.
      if (!saved && !cfg.civitai_api_key_configured) {
        const legacy = (localStorage.getItem(CIVITAI_API_KEY_KEY) ?? "").trim();
        if (legacy) {
          saved = legacy;
          cfg.civitai_api_key = legacy;
          await updateConfig(cfg);
        }
      }
      try {
        localStorage.removeItem(CIVITAI_API_KEY_KEY);
      } catch {
        // Ignore storage failures — config is the source of truth.
      }
    } catch {
      saved = "";
    }
    apiKey = saved;
    apiKeyDraft = isEnvRef(saved) ? saved.slice(4) : saved;
  }

  function loadCivitaiColumns() {
    try {
      const raw = localStorage.getItem(CIVITAI_COLUMNS_KEY);
      if (!raw) return;
      const parsed = Number(raw);
      if (!Number.isFinite(parsed)) return;
      civitaiColumns = Math.max(1, Math.min(8, Math.round(parsed)));
    } catch {
      civitaiColumns = 3;
    }
  }

  $effect(() => {
    try {
      localStorage.setItem(CIVITAI_COLUMNS_KEY, String(civitaiColumns));
    } catch {
      // Ignore persistence failures.
    }
  });

  function saveApiKey() {
    const normalized = toStoredKey(apiKeyDraft, keyEnvMode);
    apiKey = normalized;
    keySaved = true;
    keyRecommended = false;
    error = null;
    // Persist to AppConfig — the single source of truth shared with Settings and
    // the backend CivitAI lookup/download commands.
    getConfig().then((cfg) => {
      cfg.civitai_api_key = normalized || null;
      return updateConfig(cfg);
    }).then(() => keyEnv.refresh()).catch(() => { /* non-fatal */ });
    setTimeout(() => {
      keySaved = false;
    }, 1500);

    // Refresh architecture filters in the background because auth can change available models.
    void fetchArchitectures();
  }

  function normalizeArchitectures(architectures: string[]): string[] {
    return [...new Set(architectures.map((a) => a.trim()).filter((a) => !!a))]
      .sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
  }

  function applyArchitectureOptions(architectures: string[]) {
    const normalized = normalizeArchitectures(architectures);

    architectureOptions.length = 0;
    architectureOptions.push({ value: "", label: locale.t("modelhub.architecture.all_base") });
    for (const arch of normalized) {
      architectureOptions.push({ value: arch, label: arch });
    }

    if (selectedArchitecture && !normalized.includes(selectedArchitecture)) {
      selectedArchitecture = "";
    }
  }

  function mergeArchitectureOptions(architectures: string[]) {
    const existing = architectureOptions.slice(1).map((option) => option.value);
    applyArchitectureOptions([...existing, ...architectures]);
  }

  function collectArchitecturesFromModels(models: CivitaiModel[]): string[] {
    const values: string[] = [];
    for (const model of models) {
      for (const version of model.modelVersions ?? []) {
        const baseModel = version.baseModel?.trim();
        if (baseModel) values.push(baseModel);
      }
    }
    return values;
  }

  function loadArchitectureCache(): boolean {
    try {
      const raw = localStorage.getItem(CIVITAI_ARCH_CACHE_KEY);
      if (!raw) return false;

      const parsed = JSON.parse(raw) as { architectures?: string[]; updatedAt?: number };
      if (!Array.isArray(parsed.architectures) || !parsed.architectures.length) {
        return false;
      }

      applyArchitectureOptions(parsed.architectures);
      const age = Date.now() - (parsed.updatedAt ?? 0);
      return age >= 0 && age <= CIVITAI_ARCH_CACHE_MAX_AGE_MS;
    } catch {
      return false;
    }
  }

  function saveArchitectureCache(architectures: string[]) {
    try {
      localStorage.setItem(
        CIVITAI_ARCH_CACHE_KEY,
        JSON.stringify({
          architectures,
          updatedAt: Date.now(),
        }),
      );
    } catch {
      // Ignore persistence failures.
    }
  }

  function extractApiStatus(message: string): number | null {
    const m = message.match(/API error \((\d+)\):/);
    if (!m) return null;
    return Number(m[1]);
  }

  async function fetchModels(nextPage: number = 1, append: boolean = false) {
    const seq = append ? searchSeq : ++searchSeq;
    const searchQuery = query.trim();
    const searchSort = sort;
    if (append) {
      loadingMore = true;
    } else {
      loading = true;
      error = null;
      page = 1;
      nextCursor = null;
    }

    // If we are appending and have a cursor, continue with cursor-based pagination.
    const cursorParam = append ? nextCursor : null;

    if (!append && !cursorParam) {
      page = nextPage;
    }

    try {
      const response = await searchCivitaiModels({
        query: searchQuery || undefined,
        type: selectedType || undefined,
        baseModel: selectedArchitecture || undefined,
        fileFormat: selectedFileFormat || undefined,
        sort: searchSort,
        period,
        nsfw: includeNsfw,
        page: cursorParam ? undefined : (append ? nextPage : page),
        cursor: cursorParam ?? undefined,
        limit: 30,
        apiKey: clientKey || undefined,
      });
      if (seq !== searchSeq) return;

      let merged = response.items;
      if (append) {
        const existing = new Set(items.map((item) => item.id));
        const incoming = response.items.filter((item) => !existing.has(item.id));
        merged = [...items, ...incoming];
      }
      // CivitAI's text search ignores `sort`, so order those results here.
      items = searchQuery ? sortCivitaiModels(merged, searchSort) : merged;

      if (response.metadata.currentPage) {
        page = response.metadata.currentPage;
      }
      nextCursor = response.metadata.nextCursor ?? null;
      totalPages = Math.max(1, response.metadata.totalPages || 1);
      totalItems = response.metadata.totalItems || response.items.length;
      if (nextCursor) {
        hasMore = response.items.length > 0;
      } else {
        hasMore = page < totalPages && response.items.length > 0;
      }

      // Fast path: populate architectures from loaded model data immediately.
      const inferredArchitectures = collectArchitecturesFromModels(response.items);
      if (inferredArchitectures.length > 0) {
        mergeArchitectureOptions(inferredArchitectures);
        saveArchitectureCache(architectureOptions.slice(1).map((option) => option.value));
      }

      civitaiFailures = 0;
    } catch (e) {
      if (seq !== searchSeq) return;
      const message = e instanceof Error ? e.message : String(e);
      error = message;
      if (!append) {
        items = [];
        totalPages = 1;
        totalItems = 0;
        hasMore = false;
      }
      civitaiFailures += 1;

      const status = extractApiStatus(message);
      if (status === 401 || status === 403 || status === 429) {
        keyRecommended = true;
      }
      if (!apiKey.trim() && civitaiFailures >= 2) {
        keyRecommended = true;
      }
    } finally {
      if (seq === searchSeq) {
        loading = false;
        loadingMore = false;
      }
    }
  }

  async function runSearch() {
    // A pasted CivitAI model URL jumps straight to that model's card.
    const direct = parseCivitaiModelUrl(query);
    if (direct) {
      await openModelFromUrl(direct.modelId, direct.versionId);
      return;
    }
    hasMore = true;
    page = 1;
    await fetchModels(1, false);
  }

  async function loadNextPage() {
    if (loading || loadingMore || !hasMore || source !== "civitai") return;
    const next = nextCursor ? page : page + 1;
    await fetchModels(next, true);
  }

  async function fetchArchitectures() {
    const hasExistingOptions = architectureOptions.length > 1;
    loadingArchitectures = !hasExistingOptions;
    refreshingArchitectures = hasExistingOptions;
    architectureError = null;
    try {
      let timeoutId: ReturnType<typeof setTimeout> | null = null;
      const timeoutPromise = new Promise<never>((_, reject) => {
        timeoutId = setTimeout(() => {
          reject(new Error("timeout"));
        }, ARCHITECTURE_LOAD_TIMEOUT_MS);
      });

      const architectures = await Promise.race([
        listCivitaiArchitectures(clientKey || undefined),
        timeoutPromise,
      ]);

      if (timeoutId) clearTimeout(timeoutId);
      const normalized = normalizeArchitectures(architectures);
      applyArchitectureOptions(normalized);
      saveArchitectureCache(normalized);
      architectureHydratedFromApi = true;
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      if (message.includes("timeout")) {
        architectureError = locale.t("modelhub.architecture.error_timeout");
      } else {
        architectureError = locale.t("modelhub.architecture.error_load_failed");
      }
      if (!hasExistingOptions) {
        architectureOptions.length = 0;
        architectureOptions.push({ value: "", label: locale.t("modelhub.architecture.all") });
      }
    } finally {
      loadingArchitectures = false;
      refreshingArchitectures = false;
    }
  }

  async function installModel(model: CivitaiModel, file: CivitaiModelFile) {
    const category = mapCivitaiTypeToCategory(model.type);
    if (!category) {
      error = locale.t("modelhub.civitai.cannot_install", { type: model.type });
      return;
    }

    const remoteWorkerId = targetIsRemote ? targetWorkerId : null;
    const installDir = remoteWorkerId != null ? undefined : ((await pickInstallDir(category)) ?? undefined);
    if (remoteWorkerId == null && !installDir) return; // user cancelled

    const key = file.name;
    downloading = {
      ...downloading,
      [key]: { downloaded: 0, total: 0 },
    };
    downloads.trackRemoteDownload(file.name, remoteWorkerId);

    try {
      await downloadModel(
        withToken(file.downloadUrl),
        category,
        file.name,
        installDir,
        undefined,
        remoteWorkerId,
      );
      await models.refresh(remoteWorkerId ?? undefined);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      const status = extractApiStatus(message);
      if (status === 401 || status === 403) {
        keyRecommended = true;
        error = locale.t("modelhub.civitai.key_required_download");
      } else {
        error = message;
      }
    } finally {
      const next = { ...downloading };
      delete next[key];
      downloading = next;
    }
  }

  async function requestModel(model: CivitaiModel, file: CivitaiModelFile) {
    const category = mapCivitaiTypeToCategory(model.type);
    if (!category) {
      error = locale.t("modelhub.civitai.cannot_install", { type: model.type });
      return;
    }

    await modelRequests.addRequest({
      model_id: model.id,
      model_name: model.name,
      model_type: model.type,
      model_url: modelUrl(model),
      file_name: file.name,
      file_url: file.downloadUrl,
      file_size_kb: file.sizeKB,
      category,
    });
  }

  /** A CivitAI model page URL serves HTML, not model bytes. Resolve it through
   *  the CivitAI API to the version's actual file and download that instead. */
  async function installFromCivitaiPageUrl(modelId: number, versionId: number | null) {
    directInstalling = true;
    try {
      const model = await getCivitaiModel(modelId, clientKey || undefined);
      const version =
        (versionId != null ? model.modelVersions.find((v) => v.id === versionId) : undefined) ??
        model.modelVersions[0];
      const file = version?.files.find((f) => f.type === "Model") ?? version?.files[0];
      if (!version || !file) {
        directStatus = locale.t("modelhub.direct.civitai_no_files");
        return;
      }
      const category = mapCivitaiTypeToCategory(model.type) ?? directCategory;
      directCategory = category;
      directFilename = file.name;
      lastInferredDirectFilename = file.name;

      const remoteWorkerId = targetIsRemote ? targetWorkerId : null;
      const installDir = remoteWorkerId != null ? undefined : ((await pickInstallDir(category)) ?? undefined);
      if (remoteWorkerId == null && !installDir) return; // user cancelled

      downloads.trackRemoteDownload(file.name, remoteWorkerId);
      await downloadModel(
        withToken(file.downloadUrl),
        category,
        file.name,
        installDir,
        undefined,
        remoteWorkerId,
      );
      await models.refresh(remoteWorkerId ?? undefined);
      directStatus = locale.t("modelhub.direct.installed");
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      const status = extractApiStatus(message);
      if (status === 401 || status === 403) {
        keyRecommended = true;
        directStatus = locale.t("modelhub.civitai.key_required_download");
      } else {
        directStatus = message;
      }
    } finally {
      directInstalling = false;
    }
  }

  async function installFromDirectUrl() {
    directStatus = null;
    const trimmedUrl = normalizeHuggingFaceUrl(directUrl.trim());
    if (!trimmedUrl) {
      directStatus = locale.t("modelhub.direct.url_required");
      return;
    }
    // Reflect any /blob/ → /resolve/ rewrite back into the field.
    if (trimmedUrl !== directUrl) directUrl = trimmedUrl;

    const civitaiPage = parseCivitaiModelUrl(trimmedUrl);
    if (civitaiPage) {
      await installFromCivitaiPageUrl(civitaiPage.modelId, civitaiPage.versionId);
      return;
    }

    let inferredFilename = inferDirectFilenameFromUrl(trimmedUrl);
    // If neither the field nor the URL yields a name (e.g. a CivitAI download
    // link), ask the server before giving up — covers the case where Download is
    // clicked before the debounced lookup in handleDirectUrlInput has run.
    if (!directFilename.trim() && !inferredFilename) {
      try {
        const resolved = safeFilenameCandidate(await resolveDownloadFilename(trimmedUrl));
        if (resolved) {
          inferredFilename = resolved;
          lastInferredDirectFilename = resolved;
        }
      } catch {
        // Fall through to the required-filename error below.
      }
    }
    const finalFilename = filenameWithOriginalExtension(
      directFilename.trim() || inferredFilename || "",
      inferredFilename,
    );
    if (!finalFilename) {
      directStatus = locale.t("modelhub.direct.filename_required");
      return;
    }
    directFilename = finalFilename;
    if (inferredFilename) lastInferredDirectFilename = inferredFilename;

    // Detect HuggingFace model page URLs (not direct file URLs).
    // A valid HuggingFace download URL contains /resolve/ in the path.
    // A page URL like https://huggingface.co/CabalResearch/Mugen would download HTML.
    try {
      const parsed = new URL(trimmedUrl);
      const isHuggingFace =
        parsed.hostname === "huggingface.co" || parsed.hostname.endsWith(".huggingface.co");
      if (isHuggingFace && !parsed.pathname.includes("/resolve/")) {
        directStatus = locale.t("modelhub.direct.hf_page_url_error");
        return;
      }
    } catch {
      // Invalid URL — let the backend report the error
    }

    const remoteWorkerId = targetIsRemote ? targetWorkerId : null;
    const installDir = remoteWorkerId != null ? undefined : ((await pickInstallDir(directCategory)) ?? undefined);
    if (remoteWorkerId == null && !installDir) return; // user cancelled

    const expectedSha256 = hfQuickLinks.find(
      (item) => item.sha256 && item.url === trimmedUrl && item.filename === finalFilename,
    )?.sha256;

    directInstalling = true;
    downloads.trackRemoteDownload(finalFilename, remoteWorkerId);
    try {
      await downloadModel(
        trimmedUrl,
        directCategory,
        finalFilename,
        installDir,
        expectedSha256,
        remoteWorkerId,
      );
      await models.refresh(remoteWorkerId ?? undefined);
      directStatus = locale.t("modelhub.direct.installed");
    } catch (e) {
      showError(e);
      directStatus = null;
    } finally {
      directInstalling = false;
    }
  }

  function useQuickLink(item: (typeof hfQuickLinks)[number]) {
    source = "direct";
    directUrl = item.url;
    directFilename = item.filename;
    lastInferredDirectFilename = item.filename;
    directCategory = item.category;
    directStatus = null;
  }

  function topVersion(model: CivitaiModel) {
    return model.modelVersions[0];
  }

  // Per-model version choice for the detail modal (keyed by model id).
  let selectedVersionIds = $state<Record<number, number>>({});

  function selectedVersion(model: CivitaiModel) {
    const chosen = selectedVersionIds[model.id];
    if (chosen != null) {
      const match = model.modelVersions.find((v) => v.id === chosen);
      if (match) return match;
    }
    return topVersion(model);
  }

  /** Parse a CivitAI model page URL such as
   *  https://civitai.com/models/2726029/some-slug?modelVersionId=3064058
   *  into ids. Returns null for anything else, including /api/download/ URLs
   *  (those are already direct file links). */
  function parseCivitaiModelUrl(
    value: string,
  ): { modelId: number; versionId: number | null } | null {
    let parsed: URL;
    try {
      parsed = new URL(value.trim());
    } catch {
      return null;
    }
    if (!isCivitaiPageHost(parsed.hostname)) {
      return null;
    }
    const match = parsed.pathname.match(/^\/models\/(\d+)/);
    if (!match) return null;
    const versionParam = parsed.searchParams.get("modelVersionId");
    const versionId = versionParam && /^\d+$/.test(versionParam) ? Number(versionParam) : null;
    return { modelId: Number(match[1]), versionId };
  }

  /** Load a single model by id (from a pasted CivitAI URL) and open its detail modal. */
  async function openModelFromUrl(modelId: number, versionId: number | null) {
    searchSeq += 1;
    loading = true;
    loadingMore = false;
    error = null;
    try {
      const model = await getCivitaiModel(modelId, clientKey || undefined);
      items = [model];
      totalPages = 1;
      totalItems = 1;
      hasMore = false;
      nextCursor = null;
      if (versionId != null && model.modelVersions.some((v) => v.id === versionId)) {
        selectedVersionIds = { ...selectedVersionIds, [model.id]: versionId };
      }
      selectedModel = model;
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      const status = extractApiStatus(message);
      if (status === 401 || status === 403) {
        keyRecommended = true;
        error = locale.t("modelhub.civitai.key_required_download");
      } else {
        error = message;
      }
    } finally {
      loading = false;
    }
  }

  function normalizeImageUrl(url: string): string {
    if (url.startsWith("http://")) {
      url = `https://${url.slice(7)}`;
    }
    return url;
  }

  /** Rewrite CivitAI image URL to request a smaller thumbnail.
   *  CivitAI CDN URLs: .../uuid/original=true/filename.jpeg → .../uuid/width=N/filename.jpeg */
  function thumbnailUrl(url: string, width: number = 450): string {
    url = normalizeImageUrl(url);
    // Replace original=true or existing width= with requested width
    if (/\/original=true\//.test(url)) {
      return url.replace(/\/original=true\//, `/width=${width}/`);
    }
    if (/\/width=\d+\//.test(url)) {
      return url.replace(/\/width=\d+\//, `/width=${width}/`);
    }
    return url;
  }

  function isNsfwImage(img: { nsfw?: string }): boolean {
    return !!img.nsfw && img.nsfw !== "None";
  }

  function previewCandidates(model: CivitaiModel): string[] {
    const version = topVersion(model);
    if (!version?.images) return [];
    // Prefer SFW images first, then fall back to NSFW ones
    const validImages = version.images.filter(
      (img) => !!img.url && !img.url.endsWith(".mp4"),
    );
    const sfw = validImages.filter((img) => !isNsfwImage(img));
    const ordered = sfw.length > 0 ? [...sfw, ...validImages.filter((img) => isNsfwImage(img))] : validImages;
    return ordered.map((img) => thumbnailUrl(img.url, 450));
  }

  function previewImage(model: CivitaiModel): string | null {
    const candidates = previewCandidates(model);
    for (const url of candidates) {
      const key = `${model.id}::${url}`;
      if (!failedPreviewUrls[key]) return url;
    }
    return null;
  }

  function isPreviewNsfw(model: CivitaiModel): boolean {
    const version = topVersion(model);
    if (!version?.images) return false;
    const validImages = version.images.filter(
      (img) => !!img.url && !img.url.endsWith(".mp4"),
    );
    if (validImages.length === 0) return false;
    // Check if the currently displayed image is NSFW
    const imageUrl = previewImage(model);
    if (!imageUrl) return validImages.some((img) => isNsfwImage(img));
    // Find which original image matches the displayed thumbnail
    for (const img of validImages) {
      if (thumbnailUrl(img.url, 450) === imageUrl) {
        return isNsfwImage(img);
      }
    }
    return false;
  }

  function markPreviewFailed(modelId: number, url: string) {
    const key = `${modelId}::${url}`;
    if (failedPreviewUrls[key]) return;
    failedPreviewUrls = {
      ...failedPreviewUrls,
      [key]: true,
    };
  }

  function modelUrl(model: CivitaiModel): string {
    return civitaiModelPageUrl(model.id, isMatureCivitaiModel(model));
  }

  function isCardExpanded(modelId: number): boolean {
    return !!expandedCards[modelId];
  }

  function toggleCardExpanded(modelId: number) {
    expandedCards = {
      ...expandedCards,
      [modelId]: !expandedCards[modelId],
    };
  }

  onMount(() => {
    let unlisten: (() => void) | null = null;

    void loadApiKey();
    loadCivitaiColumns();
    loadArchitectureCache();
    void fetchArchitectures();

    void (async () => {
      unlisten = await ipcListen("download:progress", (event: any) => {
        const payload = event.payload as {
          filename: string;
          downloaded: number;
          total: number;
          done: boolean;
        };

        if (!payload?.filename) return;

        if (payload.done) {
          const next = { ...downloading };
          delete next[payload.filename];
          downloading = next;
          return;
        }

        downloading = {
          ...downloading,
          [payload.filename]: {
            downloaded: payload.downloaded ?? 0,
            total: payload.total ?? 0,
          },
        };
      });

      await runSearch();
      initialSearchDone = true;
    })();

    return () => {
      if (unlisten) unlisten();
      if (directFilenameResolveTimer) clearTimeout(directFilenameResolveTimer);
    };
  });
</script>

<div class="h-full overflow-y-auto p-6" style="will-change: scroll-position;" bind:this={scrollHost} onscroll={handleScroll}>
  <div class="mx-auto space-y-4">
    <div class="flex flex-col gap-1">
      <h2 class="text-lg font-semibold text-neutral-100">{locale.t("modelhub.title")}</h2>
      <p class="text-xs text-neutral-400">
        {locale.t("modelhub.civitai.description")}
      </p>
    </div>

    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap gap-2">
        <button
          class="px-3 py-1.5 text-xs rounded border transition-colors {source === 'civitai' ? 'border-indigo-500 bg-indigo-500/10 text-indigo-300' : 'border-neutral-700 text-neutral-300 hover:border-neutral-500'}"
          onclick={() => (source = "civitai")}
        >
          {locale.t("modelhub.source.civitai")}
        </button>
        <button
          class="px-3 py-1.5 text-xs rounded border transition-colors {source === 'huggingface' ? 'border-indigo-500 bg-indigo-500/10 text-indigo-300' : 'border-neutral-700 text-neutral-300 hover:border-neutral-500'}"
          onclick={() => (source = "huggingface")}
        >
          {locale.t("modelhub.source.huggingface")}
        </button>
        <button
          class="px-3 py-1.5 text-xs rounded border transition-colors {source === 'direct' ? 'border-indigo-500 bg-indigo-500/10 text-indigo-300' : 'border-neutral-700 text-neutral-300 hover:border-neutral-500'}"
          onclick={() => (source = "direct")}
        >
          {locale.t("modelhub.source.direct")}
        </button>
      </div>

      {#if models.hasSelectableWorkers}
        <div class="flex items-center gap-2 text-xs">
          <label
            for="modelhub-target-gpu"
            class="text-neutral-400"
            title={locale.t("modelhub.target_gpu_tip")}
          >
            {locale.t("modelhub.target_gpu")}
          </label>
          <select
            id="modelhub-target-gpu"
            title={locale.t("modelhub.target_gpu_tip")}
            value={targetWorkerId === null ? "" : String(targetWorkerId)}
            onchange={(e) => {
              const raw = (e.target as HTMLSelectElement).value;
              const nextId = raw === "" ? null : Number(raw);
              targetWorkerId = nextId !== null && Number.isFinite(nextId) ? nextId : null;
            }}
            class="rounded-lg border border-neutral-700 bg-neutral-800/90 px-2.5 py-1 text-xs text-neutral-100 focus:border-indigo-500 focus:outline-none"
          >
            {#if models.hasLocalWorker}
              <option value="">{locale.t("modelhub.target_gpu_local")}</option>
            {/if}
            {#each models.enabledWorkers as w (w.id)}
              <option value={String(w.id)}>
                {w.label}{w.provider === "colab"
                  ? ` (${locale.t("settings.gpu.colab.badge")})`
                  : w.is_remote
                    ? ` (${locale.t("settings.gpu.remote_badge")})`
                    : ""}
              </option>
            {/each}
          </select>
        </div>
      {/if}
    </div>

    {#if source !== "huggingface"}
    <section class="rounded-xl border border-neutral-800 bg-neutral-900/60 p-4 space-y-3">
      <div class="grid grid-cols-1 lg:grid-cols-[1fr_auto] gap-3 items-end">
        <div>
          <div class="text-xs mb-1 {keyRecommended ? 'text-red-400' : 'text-neutral-400'}">{locale.t("modelhub.civitai.api_key")} {keyRecommended ? locale.t("modelhub.civitai.required") : locale.t("modelhub.civitai.optional")}</div>
          <input
            id="civitai-api-key"
            name="civitaiApiKey"
            type={keyEnvMode ? "text" : "password"}
            autocomplete="off"
            spellcheck="false"
            bind:value={apiKeyDraft}
            class="w-full bg-neutral-800 border rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500 {keyRecommended ? 'border-red-500 ring-1 ring-red-500/50' : 'border-neutral-700'}"
            placeholder={keyEnvMode ? locale.t("settings.key_env.placeholder") : locale.t("modelhub.civitai.paste_key")}
          />
          <KeyEnvToggle
            field="civitai"
            bind:envMode={() => keyEnvMode, (v) => { keyEnvChoice = v; apiKeyDraft = ""; }}
          />
        </div>
        <div class="flex items-center gap-2">
          <button
            class="px-3 py-2 text-xs rounded bg-indigo-600 hover:bg-indigo-500 text-white transition-colors"
            onclick={saveApiKey}
          >
            {locale.t("modelhub.civitai.save_key")}
          </button>
          {#if keySaved}
            <span class="text-[11px] text-green-300">{locale.t("modelhub.civitai.key_saved")}</span>
          {/if}
        </div>
      </div>

      {#if keyRecommended}
        <div class="rounded-lg border border-red-800/70 bg-red-900/20 px-3 py-2 text-xs text-red-200 space-y-1.5">
          <p>{locale.t("modelhub.civitai.api_recommended")}</p>
          <p class="text-red-300/80">{locale.t("modelhub.civitai.api_instructions")}
            <a href="https://civitai.com/user/account" target="_blank" rel="noreferrer" class="underline hover:text-white">civitai.com/user/account</a>
            {locale.t("modelhub.civitai.api_scroll")} <span class="font-semibold">{locale.t("modelhub.civitai.api_keys_label")}</span> {locale.t("modelhub.civitai.api_click")} <span class="font-semibold">{locale.t("modelhub.civitai.api_add_key")}</span> {locale.t("modelhub.civitai.api_copy")}
          </p>
        </div>
      {/if}
    </section>
    {/if}

    {#if source === "civitai"}
      <section class="rounded-xl border border-neutral-800 bg-neutral-900/60 p-4 space-y-3">
        <div class="grid grid-cols-1 lg:grid-cols-3 gap-3">
          <div class="lg:col-span-2">
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.civitai.search")}</div>
            <input
              id="civitai-search"
              name="civitaiSearch"
              type="text"
              bind:value={query}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500"
              placeholder={locale.t("modelhub.search_placeholder")}
              onkeydown={(e) => {
                if (e.key === "Enter") runSearch();
              }}
            />
          </div>
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.civitai.type")}</div>
            <select id="civitai-type" name="civitaiType" bind:value={selectedType} class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100">
              {#each modelTypes as option}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
          </div>
        </div>

        <div class="grid grid-cols-1 lg:grid-cols-6 gap-3 items-end">
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.civitai.sort_label")}</div>
            <select id="civitai-sort" name="civitaiSort" bind:value={sort} class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100">
              {#each sortOptions as option}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
          </div>
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.civitai.period_label")}</div>
            <select id="civitai-period" name="civitaiPeriod" bind:value={period} class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100">
              {#each periodOptions as option}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
          </div>
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.civitai.base_model")}</div>
            <select id="civitai-architecture" name="civitaiArchitecture" bind:value={selectedArchitecture} class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100">
              {#each architectureOptions as option}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
            {#if !architectureHydratedFromApi}
              <button
                class="mt-1 text-[10px] text-neutral-500 hover:text-neutral-300 transition-colors"
                onclick={() => fetchArchitectures()}
                disabled={loadingArchitectures || refreshingArchitectures}
              >
                {loadingArchitectures || refreshingArchitectures ? locale.t("modelhub.civitai.loading_base_models") : locale.t("modelhub.civitai.load_base_models")}
              </button>
            {/if}
            {#if loadingArchitectures}
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t("modelhub.civitai.loading_base_from_civitai")}</p>
            {:else if refreshingArchitectures}
              <p class="text-[10px] text-neutral-500 mt-0.5">{locale.t("modelhub.civitai.refreshing_base")}</p>
            {/if}
            {#if architectureError}
              <p class="text-[10px] text-amber-300 mt-0.5">{architectureError}</p>
            {/if}
          </div>
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.civitai.format_label")}</div>
            <select id="civitai-file-format" name="civitaiFileFormat" bind:value={selectedFileFormat} class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100">
              {#each fileFormatOptions as option}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
          </div>
          <label class="flex items-center gap-2 text-xs text-neutral-300 pb-2" for="civitai-nsfw">
            <input id="civitai-nsfw" name="civitaiNsfw" type="checkbox" bind:checked={includeNsfw} class="accent-indigo-500" />
            {locale.t("modelhub.civitai.nsfw")}
          </label>
          <div class="flex items-center justify-end gap-2">
            <button
              class="px-3 py-2 text-xs rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500 hover:text-neutral-100 transition-colors"
              onclick={runSearch}
              disabled={loading}
            >
              {loading ? locale.t("modelhub.civitai.loading_btn") : locale.t("modelhub.civitai.search_btn")}
            </button>
          </div>
        </div>
      </section>

      {#if error}
        <div class="rounded-lg border border-red-900/70 bg-red-900/20 px-3 py-2 text-xs text-red-300">{error}</div>
      {/if}

      <div class="flex items-center justify-between text-xs text-neutral-500">
        <span>{formatCount(totalItems)} {locale.t("modelhub.civitai.results")}</span>
        <span>{formatCount(items.length)} {locale.t("modelhub.civitai.loaded")}</span>
      </div>

      <div class="rounded-lg border border-neutral-800 bg-neutral-900/50 px-3 py-2">
        <div class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>{locale.t("modelhub.civitai.columns")}</span>
          <span class="text-neutral-200 tabular-nums">{civitaiColumns}</span>
        </div>
        <input
          id="civitai-columns"
          name="civitaiColumns"
          type="range"
          bind:value={civitaiColumns}
          min="1"
          max="8"
          step="1"
          class="w-full accent-indigo-500"
        />
      </div>

      {#if loading}
        <div
          class="grid gap-3"
          style="grid-template-columns: repeat({civitaiColumns}, minmax(0, 1fr));"
        >
          {#each Array.from({ length: Math.max(4, civitaiColumns * 2) }) as _, idx (idx)}
            <div class="rounded-lg border border-neutral-800 bg-neutral-900/50 overflow-hidden">
              <Skeleton class="aspect-3/4 w-full rounded-none" />
            </div>
          {/each}
        </div>
      {:else if items.length === 0}
        <div class="rounded-xl border border-neutral-800 bg-neutral-900/50 p-8 text-sm text-neutral-400 text-center">
          {locale.t("modelhub.civitai.no_results")}
        </div>
      {:else}
        <div bind:this={gridContainerRef}>
          {#if topPad > 0}<div style="height: {topPad}px;"></div>{/if}
          <div
            class="grid gap-3"
            style="grid-template-columns: repeat({civitaiColumns}, minmax(0, 1fr));"
          >
            {#each visibleItems as model (model.id)}
              {@const imageUrl = previewImage(model)}
              {@const nsfwPreview = isPreviewNsfw(model)}
              <button
                type="button"
                class="group relative rounded-lg border border-neutral-800 bg-neutral-900/50 overflow-hidden text-left cursor-pointer hover:border-indigo-500/50 transition-colors"
                style="contain: layout style paint; content-visibility: auto; contain-intrinsic-size: auto 280px;"
                onclick={() => (selectedModel = model)}
              >
                <div class="relative w-full aspect-3/4 bg-neutral-900 overflow-hidden">
                  {#if imageUrl}
                    <img
                      src={imageUrl}
                      alt={model.name}
                      class="absolute inset-0 w-full h-full object-cover {nsfwPreview ? 'blur-lg scale-110' : ''}"
                      loading="lazy"
                      decoding="async"
                      referrerpolicy="no-referrer"
                      onerror={() => markPreviewFailed(model.id, imageUrl)}
                    />
                    {#if nsfwPreview}
                      <div class="absolute inset-0 flex items-center justify-center">
                        <span class="px-2 py-1 rounded bg-red-600/80 text-[10px] font-bold text-white uppercase tracking-wider">{locale.t("modelhub.civitai.nsfw_badge")}</span>
                      </div>
                    {/if}
                  {:else}
                    <div class="absolute inset-0 flex items-center justify-center text-xs text-neutral-600">
                      {locale.t("modelhub.civitai.no_preview")}
                    </div>
                  {/if}
                  <div class="absolute inset-x-0 bottom-0 bg-linear-to-t from-black/80 via-black/40 to-transparent p-2 pt-6">
                    <p class="text-xs font-medium text-white truncate">{model.name}</p>
                    <p class="text-[10px] text-neutral-300 truncate">{model.type}{model.creator?.username ? ` • ${model.creator.username}` : ""}</p>
                  </div>
                </div>
              </button>
            {/each}
          </div>
          {#if botPad > 0}<div style="height: {botPad}px;"></div>{/if}
        </div>

        <!-- Detail modal -->
        {#if selectedModel && !dirPickerOpen}
          {@const model = selectedModel}
          {@const version = selectedVersion(model)}
          {@const imageUrl = previewImage(model)}
          {@const expanded = isCardExpanded(model.id)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            use:portal
            class="fixed inset-0 z-50 flex items-center justify-center bg-black/70"
            onmousedown={(e) => { if (e.target === e.currentTarget) selectedModel = null; }}
            onkeydown={(e) => { if (e.key === "Escape") selectedModel = null; }}
          >
            <div class="relative w-full max-w-lg max-h-[85vh] overflow-y-auto rounded-xl border border-neutral-700 bg-neutral-900 shadow-2xl m-4">
              <button
                class="absolute top-3 right-3 z-10 w-7 h-7 flex items-center justify-center rounded-full bg-black/50 text-neutral-300 hover:text-white hover:bg-black/70 transition-colors text-sm"
                onclick={() => (selectedModel = null)}
              >
                ✕
              </button>

              {#if imageUrl}
                <div class="relative w-full aspect-3/4 bg-neutral-950 overflow-hidden">
                  <img
                    src={thumbnailUrl(imageUrl, 1024)}
                    alt={model.name}
                    class="w-full h-full object-cover"
                    referrerpolicy="no-referrer"
                  />
                </div>
              {/if}

              <div class="p-5 space-y-4">
                <div class="flex items-start justify-between gap-3">
                  <div>
                    <h3 class="text-base font-semibold text-neutral-100">{model.name}</h3>
                    <p class="text-xs text-neutral-400">
                      {model.type}
                      {#if model.creator?.username}
                        • {locale.t("modelhub.civitai.by")} {model.creator.username}
                      {/if}
                    </p>
                  </div>
                  <a
                    href={modelUrl(model)}
                    target="_blank"
                    rel="noreferrer"
                    class="shrink-0 px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors"
                  >
                    {locale.t("modelhub.civitai.open_on_civitai")}
                  </a>
                </div>

                <div class="grid grid-cols-3 gap-2 text-[11px]">
                  <div class="rounded border border-neutral-800 bg-neutral-950 px-2 py-1.5">
                    <div class="text-neutral-500">{locale.t("modelhub.civitai.stat_downloads")}</div>
                    <div class="text-neutral-200">{formatCount(model.stats?.downloadCount)}</div>
                  </div>
                  <div class="rounded border border-neutral-800 bg-neutral-950 px-2 py-1.5">
                    <div class="text-neutral-500">{locale.t("modelhub.civitai.stat_rating")}</div>
                    <div class="text-neutral-200">{model.stats?.rating != null ? locale.formatDecimal(model.stats.rating, 2) : "-"}</div>
                  </div>
                  <div class="rounded border border-neutral-800 bg-neutral-950 px-2 py-1.5">
                    <div class="text-neutral-500">{locale.t("modelhub.civitai.stat_votes")}</div>
                    <div class="text-neutral-200">{formatCount(model.stats?.ratingCount)}</div>
                  </div>
                </div>

                {#if version}
                  {@const hasExtraRows = version.files.length > 1}
                  <div class="space-y-2">
                    {#if model.modelVersions.length > 1}
                      <label class="block text-xs text-neutral-400">
                        {locale.t("modelhub.civitai.version")}
                        <select
                          value={version.id}
                          onchange={(e) => {
                            selectedVersionIds = {
                              ...selectedVersionIds,
                              [model.id]: Number(e.currentTarget.value),
                            };
                          }}
                          class="mt-1 w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
                        >
                          {#each model.modelVersions as v (v.id)}
                            <option value={v.id}>{v.name}{v.baseModel ? ` (${v.baseModel})` : ""}</option>
                          {/each}
                        </select>
                      </label>
                    {:else}
                      <p class="text-xs text-neutral-400">{locale.t("modelhub.civitai.version")} <span class="text-neutral-200">{version.name}</span></p>
                    {/if}
                    {#if version.baseModel}
                      <p class="text-xs text-neutral-400">{locale.t("modelhub.civitai.base_model_label")} <span class="text-neutral-200">{version.baseModel}</span></p>
                    {/if}
                    {#if version.files.length === 0}
                      <p class="text-xs text-neutral-500">{locale.t("modelhub.civitai.no_files")}</p>
                    {:else}
                      <div class="space-y-2">
                        {#each expanded || version.files.length <= 2 ? version.files : version.files.slice(0, 1) as file}
                          {@const dl = downloading[file.name]}
                          <div class="rounded border border-neutral-800 bg-neutral-950 px-3 py-2 space-y-2">
                            <div class="flex items-center justify-between gap-2">
                              <p class="text-xs text-neutral-200 truncate" title={file.name}>{file.name}</p>
                              <div class="text-[11px] text-neutral-500 shrink-0">{Math.round(file.sizeKB / 1024)} MB</div>
                            </div>
                            {#if dl}
                              {@const pct = formatPercent(dl.downloaded, dl.total)}
                              <div class="space-y-1">
                                <div class="w-full bg-neutral-800 rounded-full h-1.5 overflow-hidden">
                                  <div class="bg-indigo-400 h-full rounded-full" style="width: {pct}%"></div>
                                </div>
                                <p class="text-[10px] text-neutral-500">{locale.t("modelhub.civitai.downloading_pct", { pct: String(pct) })}</p>
                              </div>
                            {/if}
                            <div class="flex items-center gap-2">
                              <a
                                href={withToken(file.downloadUrl)}
                                target="_blank"
                                rel="noreferrer"
                                class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500 hover:text-neutral-100 transition-colors"
                              >
                                {locale.t("modelhub.civitai.open_link")}
                              </a>
                              <button
                                class="px-2 py-1 text-[11px] rounded bg-indigo-600 hover:bg-indigo-500 text-white transition-colors disabled:opacity-50"
                                onclick={() => installModel(model, file)}
                                disabled={!!dl}
                              >
                                {dl ? locale.t("modelhub.civitai.installing") : locale.t("modelhub.civitai.install_to_app")}
                              </button>
                              <button
                                class="px-2 py-1 text-[11px] rounded border border-amber-700 text-amber-300 hover:border-amber-500 hover:text-amber-200 transition-colors"
                                onclick={() => requestModel(model, file)}
                                title={locale.t("modelhub.request_download_title")}
                              >
                                {locale.t("modelhub.civitai.request_model")}
                              </button>
                            </div>
                          </div>
                        {/each}
                      </div>

                      {#if hasExtraRows}
                        <button
                          class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors"
                          onclick={() => toggleCardExpanded(model.id)}
                        >
                          {expanded ? locale.t("modelhub.civitai.show_less") : locale.t("modelhub.civitai.show_all_files", { count: String(version.files.length) })}
                        </button>
                      {/if}
                    {/if}
                  </div>
                {:else}
                  <p class="text-xs text-neutral-500">{locale.t("modelhub.civitai.no_versions")}</p>
                {/if}
              </div>
            </div>
          </div>
        {/if}
      {/if}

      <div class="flex items-center justify-center gap-2 pt-2 text-xs text-neutral-500">
        {#if loadingMore}
          <span>{locale.t("modelhub.civitai.loading_more")}</span>
        {:else if hasMore}
          <span>{locale.t("modelhub.civitai.scroll_more")}</span>
        {:else if items.length > 0}
          <span>{locale.t("modelhub.civitai.end_results")}</span>
        {/if}
      </div>
      <div class="h-8" bind:this={loadMoreSentinel}></div>
    {:else if source === "huggingface"}
      <HfBrowserTab
        {targetWorkerId}
        {targetIsRemote}
        quickLinks={hfQuickLinks}
        onUseQuickLink={useQuickLink}
      />
    {:else}
      <section class="rounded-xl border border-neutral-800 bg-neutral-900/60 p-4 space-y-3">
        <div>
          <h3 class="text-sm font-semibold text-neutral-200">{locale.t("modelhub.source.direct")}</h3>
          <p class="text-xs text-neutral-400 mt-1">{locale.t("modelhub.direct.description")}</p>
        </div>

        <div class="grid grid-cols-1 lg:grid-cols-2 gap-3">
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.direct.url")}</div>
            <input
              id="direct-url"
              name="directUrl"
              type="url"
              bind:value={directUrl}
              oninput={handleDirectUrlInput}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500"
              placeholder={locale.t("modelhub.direct.url_placeholder")}
            />
          </div>
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.direct.filename")}</div>
            <input
              id="direct-filename"
              name="directFilename"
              type="text"
              bind:value={directFilename}
              class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 placeholder-neutral-500"
              placeholder={locale.t("modelhub.direct.filename_placeholder")}
            />
          </div>
        </div>

        <div class="grid grid-cols-1 lg:grid-cols-[1fr_auto] gap-3 items-end">
          <div>
            <div class="text-xs text-neutral-400 mb-1">{locale.t("modelhub.direct.category")}</div>
            <select id="direct-category" name="directCategory" bind:value={directCategory} class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100">
              {#each categoryOptions as option}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
          </div>
          <button
            class="px-3 py-2 text-xs rounded bg-indigo-600 hover:bg-indigo-500 text-white transition-colors disabled:opacity-50"
            onclick={installFromDirectUrl}
            disabled={directInstalling}
          >
            {directInstalling ? locale.t("modelhub.direct.downloading") : locale.t("modelhub.direct.download")}
          </button>
        </div>

        {#if directStatus}
          <div class="rounded-lg border border-neutral-800 bg-neutral-900 px-3 py-2 text-xs text-neutral-300">{directStatus}</div>
        {/if}
      </section>

      <section class="rounded-xl border border-neutral-800 bg-neutral-900/60 p-4 space-y-3">
        <h3 class="text-sm font-semibold text-neutral-200">{locale.t("modelhub.hf.title")}</h3>
        <div class="grid grid-cols-1 md:grid-cols-3 gap-3">
          {#each hfQuickLinks as item}
            <div class="rounded-lg border border-neutral-800 bg-neutral-900 px-3 py-3 space-y-2">
              <p class="text-sm text-neutral-200">{item.label}</p>
              <p class="text-[11px] text-neutral-500 truncate" title={item.filename}>{item.filename}</p>
              <div class="flex items-center gap-2">
                <a href={item.url} target="_blank" rel="noreferrer" class="px-2 py-1 text-[11px] rounded border border-neutral-700 text-neutral-300 hover:border-neutral-500 hover:text-neutral-100 transition-colors">{locale.t("modelhub.hf.open")}</a>
                <button onclick={() => useQuickLink(item)} class="px-2 py-1 text-[11px] rounded border border-indigo-700 text-indigo-300 hover:border-indigo-500 hover:text-indigo-200 transition-colors">{locale.t("modelhub.hf.use")}</button>
              </div>
            </div>
          {/each}
        </div>
      </section>
    {/if}
  </div>
</div>

{#if dirPickerOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <!-- Portaled and raised above the detail modal (also portaled, z-50), which
       opens this picker from its install button. -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/60"
    onkeydown={(e) => { if (e.key === "Escape") confirmDirPick(null); }}
  >
    <div class="bg-neutral-900 border border-neutral-700 rounded-xl p-5 w-105 max-w-[92vw] space-y-3">
      <h3 class="text-sm font-semibold text-neutral-100">{locale.t("modelhub.pick_dir.title")}</h3>
      <p class="text-xs text-neutral-400">{locale.t("modelhub.pick_dir.description")}</p>
      <div class="space-y-2">
        {#each dirPickerDirs as dir}
          <button
            class="w-full text-left px-3 py-2.5 rounded-lg bg-neutral-800 hover:bg-neutral-700 border border-neutral-700 hover:border-indigo-500 transition-colors"
            onclick={() => confirmDirPick(dir.path)}
          >
            <div class="text-sm text-neutral-100 font-medium">{dir.label}</div>
            <div class="text-[11px] text-neutral-500 mt-0.5 break-all">{dir.path}</div>
          </button>
        {/each}
      </div>
      <button
        class="w-full px-3 py-2 text-sm text-neutral-400 hover:text-neutral-200 transition-colors"
        onclick={() => confirmDirPick(null)}
      >
        {locale.t("modelhub.pick_dir.cancel")}
      </button>
    </div>
  </div>
{/if}

{#if modelRequests.toastMessage}
  <div
    class="fixed bottom-4 right-4 z-50 px-4 py-2.5 rounded-lg border text-sm shadow-lg transition-all {modelRequests.toastKind === 'success'
      ? 'bg-emerald-900/90 border-emerald-700 text-emerald-200'
      : modelRequests.toastKind === 'error'
        ? 'bg-red-900/90 border-red-700 text-red-200'
        : 'bg-indigo-900/90 border-indigo-700 text-indigo-200'}"
  >
    {modelRequests.toastMessage}
  </div>
{/if}
