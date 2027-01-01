<script lang="ts">
  import { onMount } from "svelte";
  import { generation } from "../../stores/generation.svelte.js";
  import { connection } from "../../stores/connection.svelte.js";
  import { progress } from "../../stores/progress.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import {
    COMFY_VIDEO_MODELS,
    comfyVideoModelSpec,
    estimateComfyH3CostUsd,
    snapComfyVideoDuration,
  } from "../../utils/comfyVideo.js";
  import { COMFY_CREDITS_URL, formatUsd } from "../../utils/openrouterUi.js";
  import {
    checkNodeAvailable,
    detectLlmHardware,
    downloadModel,
    getModels,
    getComputeCapability,
    getConfig,
    hasHfToken,
    installH3Teacache,
    installH3Turbo,
    getH3UpscalerStatus,
    isH3TeacacheInstalled,
    readClipboardImageSafe,
    uploadAudioBytes,
    uploadImageBytes,
  } from "../../utils/api.js";
  import { ipcListen } from "../../utils/ipc.js";
  import { rifeInstall } from "../../stores/rifeInstall.svelte.js";
  import { restartComfyuiAndWait } from "../../utils/comfyuiRestart.js";
  import {
    H3_ASPECT_RATIOS,
    H3_DEFAULT_STEPS,
    H3_FPS,
    H3_MAX_DURATION_SECONDS,
    H3_BLACKWELL_COMPUTE_CAPABILITY,
    H3_MAX_MEGAPIXELS,
    H3_MAX_REF_IMAGES,
    H3_MAX_REF_VIDEOS,
    H3_MEGAPIXEL_STEP,
    H3_MIN_DURATION_SECONDS,
    H3_MIN_MEGAPIXELS,
    H3_TURBO_MAX_STEPS,
    H3_TURBO_MIN_STEPS,
    PAN2_MAX_DURATION_SECONDS,
    assessH3Vram,
    clampH3Megapixels,
    estimateH3ModelGb,
    estimateH3VramGb,
    h3UsableVramGb,
    isH3HighVramHarmful,
    isH3Nvfp4Emulated,
    snapH3ContextLength,
    snapH3ContextOverlap,
    snapLtxContextLength,
    snapLtxContextOverlap,
    snapWanContextLength,
    snapWanContextOverlap,
    suggestH3Megapixels,
  } from "../../utils/videoParams.js";
  import {
    H3_CUSTOM_TIER_LABEL_KEY,
    H3_DEFAULT_TIER,
    H3_TIERS,
    H3_PREVIEW_TAE,
    H3_TURBO_LORA,
    H3_TURBO_PRESETS,
    isPddPreset,
    isH3TinyDiffusionModel,
    h3Stack,
    h3TierFiles,
    h3TierForDiffusionModel,
  } from "../../utils/h3Models.js";
  import type { H3ModelCategory, H3ModelFile, H3TierId } from "../../utils/h3Models.js";
  import {
    LTX_DEFAULT_PRESET,
    LTX_MODEL_PAGE_URL,
    LTX_STACK_PRESETS,
    isLtxModelFilename,
    ltxPresetForDiffusion,
    ltxStackFiles,
    type LtxModelCategory,
    type LtxModelFile,
    type LtxPresetId,
  } from "../../utils/ltxModels.js";
  import {
    findWanVideoLowNoisePartner,
    isWanVideoDiffusionFilename,
    wanDiffusionChoices,
    wanLightX2vLoras,
    wanVideoStackEntries,
    type WanVideoModelCategory,
    type WanVideoModelFile,
  } from "../../utils/wanVideoModels.js";
  import {
    PAN2_DEFAULT_PRESET,
    PAN2_STACK_PRESETS,
    isFastPan2Filename,
    isPan2DiffusionFilename,
    isPan2TextEncoderFilename,
    pan2PresetForDiffusion,
    pan2StackFiles,
    type Pan2ModelFile,
    type Pan2PresetId,
  } from "../../utils/pan2Models.js";
  import { RIFE_MULTIPLIERS, RIFE_SCALE_FACTORS, interpolatedFps } from "../../utils/rife.js";
  import { scrollCapture } from "../../utils/scrollCapture.js";
  import type {
    OutputImage,
    VideoAcceleration,
    VideoAspectRatio,
    VideoEngine,
    VideoVariant,
    VideoWanMode,
  } from "../../types/index.js";
  import EditableValue from "../ui/EditableValue.svelte";
  import InfoTip from "../ui/InfoTip.svelte";
  import Spinner from "../ui/Spinner.svelte";
  import GalleryPickerModal from "../gallery/GalleryPickerModal.svelte";
  import VideoLoraStack from "./VideoLoraStack.svelte";
  import { uploadForVideo, videoReferenceSlotsFree } from "../../utils/galleryActions.js";


  /**
   * One upload target. `fl2va` exposes two (first frame / last frame), `ref2va`
   * exposes a growing list of reference slots. Keys are stable per variant so a
   * preview URL survives collapsing and re-expanding the section.
   */
  interface FrameSlot {
    key: string;
    label: string;
    filename: string | null;
    assign: (value: string | null) => void;
    /** Present on the fl2va frame slots only: records the uploaded image's own
     *  `"W:H"` so the "match image" aspect ratio has something to match. */
    assignAspect?: (value: string | null) => void;
  }

  const variants: { id: VideoVariant; labelKey: string; descKey: string }[] = [
    { id: "fl2va", labelKey: "generation.video.variant_fl2va", descKey: "generation.video.variant_fl2va_desc" },
    { id: "ref2va", labelKey: "generation.video.variant_ref2va", descKey: "generation.video.variant_ref2va_desc" },
  ];

  /** Same contract for the Turbo pack: `node_name` on `install:progress`. */
  const TURBO_PACKAGE_NAME = "ComfyUI-MiniMax-H3-Turbo";
  const TURBO_NODE_CLASS = "MiniMaxH3TurboSampler";

  /** Same contract for the TeaCache pack: `node_name` on `install:progress`. */
  const TEACACHE_PACKAGE_NAME = "ComfyUI-MiniMaxH3-TeaCache";
  const TEACACHE_NODE_CLASS = "MiniMaxH3TeaCache";


  /** One row in the download progress list, mirroring `ModelSelector`. */
  interface DlEntry {
    filename: string;
    label: string;
    downloaded: number;
    total: number;
    done: boolean;
  }

  /**
   * Read straight off the shared store rather than fetching once on mount: the
   * lazy RIFE install restarts ComfyUI, and a local one-shot copy would still be
   * holding the pre-restart lists (or an empty one) afterwards. `App.svelte`
   * refreshes the store on every connection / server-ready event.
   */
  let detectedVramGb = $state<number | null>(null);
  /** `config.vram_mode`; "high" maps to ComfyUI's `--highvram`. `null` until read. */
  let vramMode = $state<string | null>(null);
  /** `null` when the GPU probe fails or reports no CUDA device. */
  let computeCapability = $state<number | null>(null);
  /** Gate for the tier-resolving effect: probing decides the default tier. */
  let hardwareProbed = $state(false);
  let canInstallLocally = $state(false);
  $effect(() => {
    const connected = connection.connected;
    generation.videoDraftNodesReady = false;
    let active = true;
    if (connected) void getH3UpscalerStatus().then(status => {
      if (active) generation.videoDraftNodesReady = status.nodes_ready;
    }).catch(() => {});
    return () => { active = false; };
  });

  /** The quality tier driving all four model files. */
  let selectedTier = $state<H3TierId>(H3_DEFAULT_TIER);
  /** One-shot latch so the auto-resolve only overrides the user's pick once. */
  let tierResolved = $state(false);
  let selectedLtxPreset = $state<LtxPresetId>(LTX_DEFAULT_PRESET);
  let ltxPresetResolved = $state(false);
  let selectedPan2Preset = $state<Pan2PresetId>(PAN2_DEFAULT_PRESET);
  let pan2PresetResolved = $state(false);
  let hfTokenConfigured = $state<boolean | null>(null);
  let downloadingStack = $state(false);
  /** Filename of the single file a per-row button is currently fetching. */
  let downloadingFile = $state<string | null>(null);
  let stackError = $state<string | null>(null);

  let dlEntries = $state<Record<string, DlEntry>>({});
  let dlOrder = $state<string[]>([]);

  /** Same lazy-install shape for the Turbo node pack + its ~744 MB LoRA. */
  let turboInstalled = $state<boolean | null>(null);
  let turboInstalling = $state(false);
  let turboInstallStep = $state("");
  let turboInstallMessage = $state("");
  let turboInstallError = $state<string | null>(null);

  /** Same lazy-install shape as Turbo, minus the LoRA half - the pack alone is the install. */
  let teacacheInstalled = $state<boolean | null>(null);
  let teacacheInstalling = $state(false);
  let teacacheInstallStep = $state("");
  let teacacheInstallMessage = $state("");
  let teacacheInstallError = $state<string | null>(null);

  const accelerationBusy = $derived(generation.videoAccelerationInstalling || teacacheInstalling || rifeInstall.installing);
  const fixedSampling = $derived(generation.videoAcceleration !== "standard");

  let previews = $state<Record<string, string | null>>({});
  let uploadingSlot = $state<string | null>(null);
  let dropSlot = $state<string | null>(null);
  let pasteSlot = $state<string | null>(null);
  let uploadError = $state<string | null>(null);
  const MAX_REF_VIDEO_BYTES = 64 * 1024 * 1024;
  let videoPreviews = $state<Record<string, string | null>>({});
  let uploadingVideoSlot = $state<string | null>(null);
  let dropVideoSlot = $state<string | null>(null);
  let videoUploadError = $state<string | null>(null);
  let uploadingAudio = $state(false);
  let audioUploadError = $state<string | null>(null);
  let dropAudio = $state(false);
  let dropZone = $state<HTMLElement | null>(null);
  /** Frame slot key the single-pick modal is currently targeting, or null. */
  let pickerSlot = $state<string | null>(null);
  let refPickerOpen = $state(false);
  const refSlotsFree = $derived(videoReferenceSlotsFree());

  const dimensions = $derived(generation.videoDimensions);
  let randomSeed = $derived(generation.seed === "-1");

  const isH3 = $derived(generation.videoEngine === "minimax_h3");
  const isLtx = $derived(generation.videoEngine === "ltx25");
  const isWan = $derived(generation.videoEngine === "wan22");
  const isPan2 = $derived(generation.videoEngine === "pan2");
  const isComfyCloud = $derived(isH3 && generation.videoUseComfyCloud);
  const isWanS2v = $derived(isWan && generation.videoWanMode === "s2v");
  const wanIsDual = $derived(
    isWan &&
      generation.videoWanDualExpert &&
      generation.videoWanMode !== "ti2v_5b" &&
      generation.videoWanMode !== "s2v",
  );
  const supportsContextWindows = $derived(!isComfyCloud && (isH3 || isLtx || isWan));
  const ctxLength = $derived(
    isLtx
      ? snapLtxContextLength(generation.videoContextLength)
      : isWan
        ? snapWanContextLength(generation.videoContextLength)
        : snapH3ContextLength(generation.videoContextLength),
  );
  const ctxOverlap = $derived(
    isLtx
      ? snapLtxContextOverlap(generation.videoContextOverlap, ctxLength)
      : isWan
        ? snapWanContextOverlap(generation.videoContextOverlap, ctxLength)
        : snapH3ContextOverlap(generation.videoContextOverlap, ctxLength),
  );
  const ctxMinLength = $derived(isLtx || isWan ? 17 : 22);
  const ctxMaxLength = $derived(isLtx ? 513 : 241);
  const ctxStepLength = $derived(isLtx ? 8 : isWan ? 4 : 17);
  const ctxMinOverlap = $derived(isH3 ? 5 : 0);
  const ctxMaxOverlap = $derived(isH3 ? Math.max(5, ctxLength - 17) : isLtx ? Math.max(0, (ctxLength - 9) & ~7) : Math.max(0, ctxLength - 1));
  const ctxStepOverlap = $derived(isLtx ? 8 : isWan ? 1 : 17);
  const comfySpec = $derived(comfyVideoModelSpec(generation.videoComfyModel));
  const showsFrameSlots = $derived(
    isLtx || isPan2 || (isH3 && generation.videoVariant === "fl2va") || (isWan && generation.videoWanMode !== "t2v"),
  );
  const showsLastFrameSlot = $derived(
    (isH3 && generation.videoVariant === "fl2va" && !(isComfyCloud && !comfySpec.supportsLastFrame)) ||
      isLtx ||
      (isWan && generation.videoWanMode === "i2v"),
  );
  const comfyCostUsd = $derived(
    isComfyCloud
      ? estimateComfyH3CostUsd(
          generation.videoComfyModel,
          generation.videoComfyResolution,
          generation.videoDurationSeconds,
          generation.videoVariant,
          generation.videoRefImageFilenames.length,
          generation.videoComfyAudio,
        )
      : null,
  );
  const durationMin = $derived(isComfyCloud ? comfySpec.minDuration : H3_MIN_DURATION_SECONDS);
  const durationMax = $derived(
    isComfyCloud ? comfySpec.maxDuration : isPan2 ? PAN2_MAX_DURATION_SECONDS : H3_MAX_DURATION_SECONDS,
  );
  const durationStep = $derived(isComfyCloud ? 1 : 0.5);

  /** Highest filled reference slot, so the list grows one empty slot at a time. */
  const maxRefSlots = $derived(
    isComfyCloud ? Math.max(1, comfySpec.maxRefImages) : H3_MAX_REF_IMAGES,
  );
  const visibleRefSlots = $derived(
    Math.min(
      maxRefSlots,
      generation.videoRefImages.reduce((last, value, index) => (value ? index + 1 : last), 0) + 1,
    ),
  );
  const visibleRefVideoSlots = $derived(
    Math.min(
      H3_MAX_REF_VIDEOS,
      generation.videoRefVideos.reduce((last, value, index) => (value ? index + 1 : last), 0) + 1,
    ),
  );

  const slots = $derived<FrameSlot[]>(
    isH3 && generation.videoVariant === "ref2va"
      ? Array.from({ length: visibleRefSlots }, (_, index) => ({
          key: `ref${index}`,
          label: locale.t("generation.video.ref_slot", { index: index + 1 }),
          filename: generation.videoRefImages[index] ?? null,
          assign: (value: string | null) => {
            generation.videoRefImages = generation.videoRefImages.map((current, i) =>
              i === index ? value : current,
            );
          },
        }))
      : showsFrameSlots
        ? [
            {
              key: "first",
              label: locale.t(
                isWanS2v
                  ? "generation.video.wan_s2v_ref_image"
                  : "generation.video.first_frame",
              ),
              filename: generation.videoFirstFrame,
              assign: (value) => (generation.videoFirstFrame = value),
              assignAspect: (value) => (generation.videoFirstFrameAspect = value),
            },
            // Hidden rather than overwritten while the first frame doubles as the
            // last one, so a separately uploaded last frame comes back on untick.
            ...(generation.videoFirstFrameAsLast || !showsLastFrameSlot
              ? []
              : [
                  {
                    key: "last",
                    label: locale.t("generation.video.last_frame"),
                    filename: generation.videoLastFrame,
                    assign: (value: string | null) => (generation.videoLastFrame = value),
                    assignAspect: (value: string | null) =>
                      (generation.videoLastFrameAspect = value),
                  },
                ]),
          ]
        : [],
  );

  /** The store list ComfyUI scans for a given local video category. */
  function listFor(category: H3ModelCategory | LtxModelCategory | WanVideoModelCategory): string[] {
    if (category === "diffusion_models") return models.diffusionModels;
    if (category === "text_encoders") return models.textEncoders;
    if (category === "loras") return models.loras;
    if (category === "latent_upscale_models") return models.latentUpscaleModels;
    if (category === "audio_encoders") return models.audioEncoders;
    return models.vaes;
  }

  /**
   * The name ComfyUI knows a stack file by, or `null` when it is not on disk.
   * Entries can carry a subdirectory prefix (`h3/minimax_....safetensors`), and
   * the workflow needs that exact string, so match on the basename and return
   * whatever the scan reported.
   */
  function installedName(
    file: { filename: string; category: H3ModelCategory | LtxModelCategory | WanVideoModelCategory },
  ): string | null {
    const wanted = file.filename.toLowerCase();
    return (
      listFor(file.category).find((entry) => {
        const base = entry.replace(/\\/g, "/").split("/").pop() ?? entry;
        return base.toLowerCase() === wanted;
      }) ?? null
    );
  }

  const stack = $derived(h3Stack(selectedTier, generation.videoVariant));
  const tierFiles = $derived(h3TierFiles(selectedTier));
  const missingTierFiles = $derived(
    tierFiles.filter((entry) => installedName(entry.file) === null).map((entry) => entry.file),
  );
  const tierDownloadBytes = $derived(
    missingTierFiles.reduce((total, file) => total + file.sizeBytes, 0),
  );

  const ltxPresetSpec = $derived(LTX_STACK_PRESETS.find((p) => p.id === selectedLtxPreset) ?? null);
  const ltxFiles = $derived(
    ltxStackFiles(selectedLtxPreset, generation.videoTwoStageUpscale),
  );
  const missingLtxFiles = $derived(
    ltxFiles.filter((entry) => installedName(entry.file) === null).map((entry) => entry.file),
  );
  const ltxDownloadBytes = $derived(
    missingLtxFiles.reduce((total, file) => total + file.sizeBytes, 0),
  );

  const wanEntries = $derived(
    wanVideoStackEntries(generation.videoWanMode, generation.videoWanDualExpert),
  );
  const missingWanFiles = $derived(
    wanEntries.filter((entry) => installedName(entry.file) === null).map((entry) => entry.file),
  );
  const wanDownloadBytes = $derived(
    missingWanFiles.reduce((total, file) => total + file.sizeBytes, 0),
  );
  const wanTurboLoraFiles = $derived(wanLightX2vLoras(generation.videoWanMode));
  const missingWanTurboLoras = $derived(
    wanTurboLoraFiles.filter((file) => installedName(file) === null),
  );
  const wanHighChoices = $derived(
    wanDiffusionChoices(models.diffusionModels, generation.videoWanMode, "high"),
  );
  const wanLowChoices = $derived(
    wanDiffusionChoices(models.diffusionModels, generation.videoWanMode, "low"),
  );
  const ltxDiffusionChoices = $derived.by(() => {
    const matched = models.diffusionModels.filter((m) => isLtxModelFilename(m));
    return matched.length > 0 ? matched : models.diffusionModels;
  });
  const pan2Files = $derived(pan2StackFiles(selectedPan2Preset));
  const missingPan2Files = $derived(
    pan2Files.filter((entry) => installedName(entry.file) === null).map((entry) => entry.file),
  );
  const pan2DownloadBytes = $derived(
    missingPan2Files.reduce((total, file) => total + file.sizeBytes, 0),
  );
  const pan2DiffusionChoices = $derived.by(() => {
    const matched = models.diffusionModels.filter((m) => isPan2DiffusionFilename(m));
    return matched.length > 0 ? matched : models.diffusionModels;
  });
  /** NVFP4 runs anywhere but is only worth picking on Blackwell. */
  const tierUnderpowered = $derived(
    selectedTier === "nvfp4" &&
      computeCapability !== null &&
      computeCapability < H3_BLACKWELL_COMPUTE_CAPABILITY,
  );

  const turboPreset = $derived(generation.effectiveVideoTurboPreset);
  const loraPresetSelected = $derived(turboPreset.id !== "larryvrh");
  let loraPresetNodesReady = $state(false);
  let sparseAttnAvailable = $state<boolean | null>(null);
  const turboLoraName = $derived(installedName(turboPreset.file));
  /**
   * A LightX2V/PDD preset fixes its own adapter file, so the custom picker shows
   * that file read-only - but only while Turbo is on. The preset select is
   * hidden with Turbo off, so locking the picker then left it grey with no
   * visible reason and no way back.
   */
  const turboLoraLocked = $derived(generation.videoTurboEnabled && loraPresetSelected);
  const tinyTurboMismatch = $derived(
    generation.videoTurboEnabled &&
      (selectedTier === "tiny_int8" || isH3TinyDiffusionModel(generation.videoDiffusionModel)),
  );
  $effect(() => { generation.videoPresetLora = loraPresetSelected ? turboLoraName : null; });
  /** Whether a LoRA filename (any basename) is present in the LoRA list. */
  function loraInstalled(filename: string): boolean {
    const wanted = filename.toLowerCase();
    return models.loras.some((entry) => {
      const base = entry.replace(/\\/g, "/").split("/").pop() ?? entry;
      return base.toLowerCase() === wanted;
    });
  }
  /**
   * Both the node pack and the LoRA file have to be present. For custom tier the
   * user picks their own LoRA, so check `generation.videoTurboLora` instead of
   * the hard-coded standard file.
   */
  const turboReady = $derived(
    (loraPresetSelected ? loraPresetNodesReady : turboInstalled === true) &&
      (selectedTier === "custom" && !loraPresetSelected
        ? loraInstalled(generation.videoTurboLora)
        : turboLoraName !== null),
  );
  /** No adapter file for TeaCache - the node pack alone gates the toggle. */
  const teacacheReady = $derived(teacacheInstalled === true);

  const modelGb = $derived(estimateH3ModelGb(generation.videoDiffusionModel));
  /**
   * An NVFP4 DiT on a pre-Blackwell card pays a transient-memory penalty the
   * file size does not show, so the same settings need a bigger card there.
   */
  const nvfp4Emulated = $derived(
    isH3Nvfp4Emulated(generation.videoDiffusionModel, computeCapability),
  );
  const vramOptions = $derived({ nvfp4Emulated });
  /**
   * Compared against usable VRAM, not the sticker capacity: the desktop holds a
   * slice of every card, and on a small one that slice decides whether a pass
   * fits. `null` while the hardware probe has not answered.
   */
  const usableVramGb = $derived(h3UsableVramGb(detectedVramGb));
  const estimatedVramGb = $derived(
    estimateH3VramGb(
      dimensions.width,
      dimensions.height,
      generation.videoFrameLength,
      modelGb,
      vramOptions,
    ),
  );
  const vramVerdict = $derived(assessH3Vram(estimatedVramGb, usableVramGb));
  /**
   * The pixel budget that would fit comfortably, offered only when it is not
   * the one already selected - repeating the current value back reads as a
   * broken suggestion rather than a reassurance.
   */
  const suggestedMegapixels = $derived(
    suggestH3Megapixels(
      generation.resolvedVideoAspectRatio,
      generation.videoFrameLength,
      modelGb,
      usableVramGb,
      vramOptions,
    ),
  );
  const showSuggestion = $derived(
    suggestedMegapixels !== null && suggestedMegapixels !== generation.videoMegapixels,
  );
  /**
   * Written out rather than toggled per class so the /20 tints survive. Both
   * tiers are advisory, not alarms: the estimate is a rough one, generation is
   * never blocked, and a red banner over a setup that would have worked fine
   * costs more trust than it saves.
   */
  const vramBannerClass = $derived(
    vramVerdict === "over"
      ? "border-amber-600/50 bg-amber-900/20 text-amber-200"
      : "border-sky-700/50 bg-sky-900/20 text-sky-200",
  );

  /**
   * VRAM Mode "high" force-loads the whole DiT instead of staging it, which on a
   * card this model barely fits leaves nothing for activations and drags every
   * sampler step over PCIe. It never raises an out-of-memory error, so without
   * this banner the only symptom is a generation that takes an hour.
   */
  const highVramWarning = $derived(
    vramMode === "high" && isH3HighVramHarmful(modelGb, detectedVramGb),
  );

  /** Coarse stage weights - the install has no single measurable total. */
  const turboInstallPercent = $derived(
    { clone: 25, done: 40, lora: 55, restart: 80, verify: 95 }[turboInstallStep] ?? 10,
  );
  /** No LoRA-download stage here, so the weights compress to three steps. */
  const teacacheInstallPercent = $derived(
    { clone: 30, restart: 65, verify: 90 }[teacacheInstallStep] ?? 10,
  );

  function dlPercent(entry: DlEntry): number {
    return entry.total > 0 ? Math.round((entry.downloaded / entry.total) * 100) : 0;
  }

  onMount(() => {
    if (models.diffusionModels.length === 0 && !models.loading) void models.refresh();
    void loadHardware();
    rifeInstall.listen();
    void rifeInstall.refresh();
    void loadTeacacheState();
    const unlistenInstall = ipcListen("install:progress", (event: any) => {
      const data = event.payload as { node_name: string; step: string; message: string };
      if (data.node_name === TURBO_PACKAGE_NAME) {
        turboInstallStep = data.step;
        turboInstallMessage = data.message;

      } else if (data.node_name === TEACACHE_PACKAGE_NAME) {
        teacacheInstallStep = data.step;
        teacacheInstallMessage = data.message;
      }
    });
    // Other download sources (setup wizard, ModelSelector) share this event, so
    // only rows this panel seeded are ever touched.
    const unlistenDownload = ipcListen("download:progress", (event: any) => {
      const data = event.payload as {
        filename: string;
        downloaded: number;
        total: number;
        done: boolean;
      };
      const existing = dlEntries[data.filename];
      if (!existing) return;
      dlEntries = {
        ...dlEntries,
        [data.filename]: {
          ...existing,
          downloaded: data.downloaded,
          total: data.total || existing.total,
          done: data.done,
        },
      };
    });
    return () => {
      void unlistenInstall.then((fn) => fn());
      void unlistenDownload.then((fn) => fn());
      for (const url of Object.values(videoPreviews)) {
        if (url) URL.revokeObjectURL(url);
      }
    };
  });

  async function loadHardware() {
    try {
      const hardware = await detectLlmHardware();
      const maxVramMb = hardware.gpus.reduce((max, gpu) => Math.max(max, gpu.vram_mb), 0);
      detectedVramGb = maxVramMb > 0 ? maxVramMb / 1024 : null;
    } catch {
      detectedVramGb = null;
    }
    try {
      const [config, hasToken] = await Promise.all([
        getConfig(),
        hasHfToken().catch(() => false),
      ]);
      vramMode = config.vram_mode;
      canInstallLocally = config.server_mode === "autolaunch";
      hfTokenConfigured = Boolean(config.hf_token_configured || hasToken);
    } catch {
      vramMode = null;
    }
    try {
      computeCapability = await getComputeCapability();
    } catch {
      computeCapability = null;
    }
    // Releases the tier-resolving effect, whether or not the probes answered.
    hardwareProbed = true;
  }

  async function loadTurboState() {
    try {
      const ready = await Promise.all([TURBO_NODE_CLASS, "LoraLoaderModelOnly", "MiniMaxH3SigmaShift"].map(name => checkNodeAvailable(name)));
      turboInstalled = ready[0];
      loraPresetNodesReady = ready[1] && ready[2];
      // Disk presence alone never enables an unloaded or broken package.
    } catch {
      turboInstalled = null;
      loraPresetNodesReady = false;
    }
  }

  async function loadSparseAttnState() {
    try {
      const available = await checkNodeAvailable("BlockSparseAttention", [
        "selection",
        "min_tokens",
        "sink_conditioning",
      ]);
      sparseAttnAvailable = available;
      if (available === false && generation.sparseAttention !== "") {
        generation.sparseAttention = "";
        generation.saveSettings();
      }
    } catch {
      sparseAttnAvailable = null;
    }
  }

  $effect(() => {
    if (connection.connected) {
      void loadTurboState();
      void loadSparseAttnState();
    } else {
      turboInstalled = false;
      loraPresetNodesReady = false;
      sparseAttnAvailable = null;
    }
  });

  $effect(() => {
    generation.videoAccelerationReady = connection.connected && (
      generation.videoAcceleration === "standard" ||
      (generation.videoAcceleration === "turbo" && turboReady)
    );
  });

  function selectAcceleration(event: Event) {
    const mode = (event.currentTarget as HTMLSelectElement).value as VideoAcceleration;
    generation.videoAcceleration = mode;
    generation.saveSettings();
  }

  async function loadTeacacheState() {
    try {
      teacacheInstalled = await isH3TeacacheInstalled();
    } catch {
      teacacheInstalled = null;
    }
  }

  /**
   * Point the store's four model fields at the selected tier. Missing files are
   * assigned `null` on purpose: that is what makes `videoModelsReady` false and
   * surfaces the download button, instead of leaving a stale name from the
   * previous tier pointing at a file the workflow would then fail to load.
   */
  function applyStack() {
    if (!stack) return;
    const next = {
      videoDiffusionModel: installedName(stack.diffusion),
      videoClipModel: installedName(stack.textEncoder),
      videoVaeModel: installedName(stack.videoVae),
      videoAudioVaeModel: installedName(stack.audioVae),
    };
    let changed = false;
    for (const [key, value] of Object.entries(next) as [
      keyof typeof next,
      string | null,
    ][]) {
      if (generation[key] !== value) {
        generation[key] = value;
        changed = true;
      }
    }
    if (changed) generation.saveSettings();
  }

  function applyLtxStack() {
    if (selectedLtxPreset === "custom") return;
    const preset = LTX_STACK_PRESETS.find((p) => p.id === selectedLtxPreset);
    if (!preset) return;
    const next = {
      videoDiffusionModel: installedName(preset.diffusion),
      videoClipModel: installedName(preset.textEncoder),
      videoVaeModel: installedName(preset.videoVae),
      videoAudioVaeModel: installedName(preset.audioVae),
      videoLatentUpscaler:
        installedName(preset.latentUpscaler) ?? models.latentUpscaleModels[0] ?? null,
    };
    let changed = false;
    for (const [key, value] of Object.entries(next) as [keyof typeof next, string | null][]) {
      if (generation[key] !== value) {
        generation[key] = value;
        changed = true;
      }
    }
    if (changed) generation.saveSettings();
  }

  function resolveLtxPreset(): LtxPresetId {
    const fromStore = ltxPresetForDiffusion(generation.videoDiffusionModel);
    if (fromStore) return fromStore;
    if (generation.videoDiffusionModel && isLtxModelFilename(generation.videoDiffusionModel)) {
      return "custom";
    }
    for (const preset of LTX_STACK_PRESETS) {
      if (installedName(preset.diffusion) !== null) return preset.id;
    }
    return LTX_DEFAULT_PRESET;
  }

  function applyWanStack() {
    const entries = wanVideoStackEntries(generation.videoWanMode, generation.videoWanDualExpert);
    const diffEntry = entries.find((e) => e.slot === "diffusion");
    const lowEntry = entries.find((e) => e.slot === "low_noise");
    const clipEntry = entries.find((e) => e.slot === "text_encoder");
    const vaeEntry = entries.find((e) => e.slot === "vae");
    const audioEncEntry = entries.find((e) => e.slot === "audio_encoder");

    let diff = diffEntry ? installedName(diffEntry.file) : null;
    if (!diff) {
      const fallback = wanDiffusionChoices(models.diffusionModels, generation.videoWanMode, "high").find(
        (m) => isWanVideoDiffusionFilename(m),
      );
      diff = fallback ?? null;
    }

    let low: string | null = null;
    if (
      generation.videoWanDualExpert &&
      generation.videoWanMode !== "ti2v_5b" &&
      generation.videoWanMode !== "s2v"
    ) {
      low =
        (lowEntry ? installedName(lowEntry.file) : null) ??
        findWanVideoLowNoisePartner(diff, models.diffusionModels);
    }

    let clip = clipEntry ? installedName(clipEntry.file) : null;
    if (!clip) {
      clip =
        models.textEncoders.find((c) => {
          const lower = c.toLowerCase();
          return lower.includes("umt5") || lower.includes("wan");
        }) ?? null;
    }

    let vae = vaeEntry ? installedName(vaeEntry.file) : null;
    if (!vae) {
      const want5b = generation.videoWanMode === "ti2v_5b";
      vae =
        models.vaes.find((v) => {
          const lower = v.toLowerCase();
          return want5b
            ? lower.includes("wan2.2") || lower.includes("wan2_2")
            : lower.includes("wan_2.1") || lower.includes("wan2.1") || lower.includes("wan2_1");
        }) ?? null;
    }

    const next: Partial<{
      videoDiffusionModel: string | null;
      videoLowNoiseModel: string | null;
      videoClipModel: string | null;
      videoVaeModel: string | null;
      videoAudioEncoder: string | null;
    }> = {
      videoDiffusionModel: diff,
      videoLowNoiseModel: low,
      videoClipModel: clip,
      videoVaeModel: vae,
    };
    if (generation.videoWanMode === "s2v") {
      next.videoAudioEncoder =
        (audioEncEntry ? installedName(audioEncEntry.file) : null) ??
        models.audioEncoders.find((a) => a.toLowerCase().includes("wav2vec")) ??
        models.audioEncoders[0] ??
        null;
    }
    let changed = false;
    for (const [key, value] of Object.entries(next) as [keyof typeof next, string | null][]) {
      if (value !== undefined && generation[key] !== value) {
        (generation[key] as string | null) = value;
        changed = true;
      }
    }
    if (changed) generation.saveSettings();
  }

  function resolvePan2Preset(): Pan2PresetId {
    const fromStore = pan2PresetForDiffusion(generation.videoDiffusionModel);
    if (fromStore) return fromStore;
    if (generation.videoDiffusionModel && isPan2DiffusionFilename(generation.videoDiffusionModel)) {
      return "custom";
    }
    for (const preset of PAN2_STACK_PRESETS) {
      if (installedName(preset.diffusion) !== null) return preset.id;
    }
    return PAN2_DEFAULT_PRESET;
  }

  function applyPan2Stack() {
    if (selectedPan2Preset === "custom") return;
    const preset = PAN2_STACK_PRESETS.find((p) => p.id === selectedPan2Preset);
    if (!preset) return;

    let clip = installedName(preset.textEncoder);
    if (!clip) {
      clip = models.textEncoders.find((c) => isPan2TextEncoderFilename(c)) ?? null;
    }

    let vae = installedName(preset.vae);
    if (!vae) {
      vae =
        models.vaes.find((v) => {
          const lower = v.toLowerCase();
          return lower.includes("wan2.2") || lower.includes("wan2_2");
        }) ?? null;
    }

    const next = {
      videoDiffusionModel: installedName(preset.diffusion),
      videoClipModel: clip,
      videoVaeModel: vae,
    };
    let changed = false;
    for (const [key, value] of Object.entries(next) as [keyof typeof next, string | null][]) {
      if (generation[key] !== value) {
        generation[key] = value;
        changed = true;
      }
    }
    if (changed) generation.saveSettings();
  }

  function applyPan2SamplingDefaults(presetId: Pan2PresetId) {
    const spec = PAN2_STACK_PRESETS.find((p) => p.id === presetId);
    const isFast = spec ? spec.isFast : isFastPan2Filename(generation.videoDiffusionModel);
    generation.steps = spec ? spec.defaultSteps : isFast ? 8 : 50;
    generation.cfg = spec ? spec.defaultCfg : isFast ? 1.0 : 2.5;
    generation.videoSampler = "euler";
    generation.videoScheduler = "simple";
    if (isFast) {
      if (sparseAttnAvailable !== false) {
        generation.sparseAttention = "vsa";
        generation.sparseAttentionKeepPercent = 10;
      }
    } else if (generation.sparseAttention === "vsa") {
      generation.sparseAttention = "";
    }
  }

  function applyActiveEngineStack() {
    if (generation.videoEngine === "ltx25") {
      if (!ltxPresetResolved) {
        selectedLtxPreset = resolveLtxPreset();
        ltxPresetResolved = true;
      }
      applyLtxStack();
      return;
    }
    if (generation.videoEngine === "wan22") {
      applyWanStack();
      return;
    }
    if (generation.videoEngine === "pan2") {
      if (!pan2PresetResolved) {
        selectedPan2Preset = resolvePan2Preset();
        pan2PresetResolved = true;
      }
      applyPan2Stack();
      return;
    }
    if (!tierResolved) {
      selectedTier = resolveTier();
      tierResolved = true;
    }
    // Custom tier: the user manages all four model fields directly from the
    // selects below — applyStack would overwrite them with null (no fixed files).
    if (selectedTier !== "custom") {
      applyStack();
    }
  }

  function selectEngine(nextEngine: VideoEngine) {
    if (generation.videoEngine === nextEngine) return;
    generation.videoEngine = nextEngine;
    if (nextEngine !== "minimax_h3") {
      generation.videoUseComfyCloud = false;
    }
    if (nextEngine !== "pan2" && generation.videoDurationSeconds > H3_MAX_DURATION_SECONDS) {
      generation.videoDurationSeconds = H3_MAX_DURATION_SECONDS;
    }
    if ((nextEngine === "ltx25" || nextEngine === "wan22") && generation.sparseAttention === "vsa") {
      generation.sparseAttention = "";
    }
    if (nextEngine === "ltx25") {
      if (generation.cfg > 1.5) generation.cfg = 1.0;
      if (!generation.videoSampler) generation.videoSampler = "euler_ancestral";
      ltxPresetResolved = false;
    } else if (nextEngine === "wan22") {
      if (generation.steps < 4 || generation.steps > 50) generation.steps = 20;
      if (generation.cfg <= 1.2) generation.cfg = 3.5;
      generation.videoSampler = "euler";
      generation.videoScheduler = "simple";
    } else if (nextEngine === "pan2") {
      selectedPan2Preset = resolvePan2Preset();
      pan2PresetResolved = true;
      applyPan2SamplingDefaults(selectedPan2Preset);
    }
    stackError = null;
    applyActiveEngineStack();
    generation.saveSettings();
  }

  function selectWanMode(nextMode: VideoWanMode) {
    if (generation.videoWanMode === nextMode) return;
    generation.videoWanMode = nextMode;
    if (nextMode === "t2v" && generation.videoAspectRatio === "auto") {
      generation.videoAspectRatio = "16:9";
    }
    applyWanStack();
    generation.saveSettings();
  }

  /**
   * Resolve the active engine stack once per session, then keep the store's
   * model fields in step with what is on disk.
   */
  $effect(() => {
    // Tracked so a `models.refresh()` (post-download, post-restart) re-runs this.
    void models.diffusionModels;
    void models.textEncoders;
    void models.vaes;
    void models.latentUpscaleModels;
    void models.audioEncoders;
    if (models.loading || !hardwareProbed) return;
    applyActiveEngineStack();
  });

  $effect(() => {
    if (
      generation.videoFirstFramePreviewUrl &&
      previews.first !== generation.videoFirstFramePreviewUrl
    ) {
      setPreview("first", generation.videoFirstFramePreviewUrl);
    }
  });

  /**
   * Best tier for this machine: persisted "custom" wins immediately; else
   * whatever the store's diffusion model filename implies; else whatever is
   * installed; else NVFP4 on Blackwell and the int8 default below.
   */
  function resolveTier(): H3TierId {
    // If the user explicitly chose custom last session, restore it.
    if (generation.videoModelTier === "custom") return "custom";
    const fromStore = h3TierForDiffusionModel(generation.videoDiffusionModel);
    if (fromStore) return fromStore;
    for (const tier of H3_TIERS) {
      const files = [tier.diffusion.fl2va, tier.diffusion.ref2va];
      if (files.some((file) => installedName(file) !== null)) return tier.id;
    }
    if (computeCapability !== null && computeCapability >= H3_BLACKWELL_COMPUTE_CAPABILITY) {
      return "nvfp4";
    }
    return H3_DEFAULT_TIER;
  }

  function selectTier(event: Event) {
    selectedTier = (event.currentTarget as HTMLSelectElement).value as H3TierId;
    generation.videoModelTier = selectedTier;
    generation.saveSettings();
    tierResolved = true;
    stackError = null;
    if (selectedTier !== "custom") {
      applyStack();
    }
  }

  /**
   * Fetch a set of model files in parallel with per-file progress, the same way
   * `ModelSelector.selectRecommended()` does. Sizes come from the registry so
   * the bars are meaningful before the first `download:progress` lands.
   */
  async function runDownloads(
    files: Array<{ filename: string; url: string; category: string; sizeBytes: number; sha256?: string }>,
  ) {
    const seeded: Record<string, DlEntry> = {};
    for (const file of files) {
      seeded[file.filename] = {
        filename: file.filename,
        label: file.filename,
        downloaded: 0,
        total: file.sizeBytes,
        done: false,
      };
    }
    dlEntries = seeded;
    dlOrder = files.map((file) => file.filename);
    try {
      await Promise.all(
        files.map((file) => downloadModel(file.url, file.category, file.filename, undefined, file.sha256)),
      );
    } finally {
      await models.refresh();
      dlEntries = {};
      dlOrder = [];
    }
  }

  async function downloadStack() {
    if (downloadingStack || missingTierFiles.length === 0) return;
    downloadingStack = true;
    stackError = null;
    try {
      await runDownloads(missingTierFiles);
      applyStack();
    } catch (e) {
      stackError = String(e);
    } finally {
      downloadingStack = false;
    }
  }

  async function downloadLtxStack() {
    if (downloadingStack || missingLtxFiles.length === 0) return;
    downloadingStack = true;
    stackError = null;
    try {
      await runDownloads(missingLtxFiles);
      applyLtxStack();
    } catch (e) {
      stackError = String(e);
    } finally {
      downloadingStack = false;
    }
  }

  async function downloadWanStack() {
    if (downloadingStack || missingWanFiles.length === 0) return;
    downloadingStack = true;
    stackError = null;
    try {
      await runDownloads(missingWanFiles);
      applyWanStack();
    } catch (e) {
      stackError = String(e);
    } finally {
      downloadingStack = false;
    }
  }

  async function downloadPan2Stack() {
    if (downloadingStack || missingPan2Files.length === 0) return;
    downloadingStack = true;
    stackError = null;
    try {
      await runDownloads(missingPan2Files);
      applyPan2Stack();
    } catch (e) {
      stackError = String(e);
    } finally {
      downloadingStack = false;
    }
  }

  async function downloadWanTurboLoras() {
    if (downloadingStack || downloadingFile || missingWanTurboLoras.length === 0) return;
    downloadingStack = true;
    stackError = null;
    try {
      await runDownloads(missingWanTurboLoras);
      const [highLora, lowLora] = wanTurboLoraFiles;
      if (highLora) {
        const installedHigh = installedName(highLora);
        if (installedHigh && !generation.videoLoras.some((l) => l.name === installedHigh)) {
          generation.addVideoLora(installedHigh);
        }
      }
      if (lowLora && generation.videoWanDualExpert) {
        const installedLow = installedName(lowLora);
        if (installedLow && !generation.videoLowNoiseLoras.some((l) => l.name === installedLow)) {
          generation.addVideoLowNoiseLora(installedLow);
        }
      }
      generation.steps = 4;
      generation.cfg = 1.0;
      generation.saveSettings();
    } catch (e) {
      stackError = String(e);
    } finally {
      downloadingStack = false;
    }
  }

  /** Fetch one row's file. Same plumbing as the bulk button, one entry deep. */
  async function downloadOne(
    file: H3ModelFile | LtxModelFile | WanVideoModelFile | Pan2ModelFile,
  ) {
    if (downloadingStack || downloadingFile) return;
    downloadingFile = file.filename;
    stackError = null;
    try {
      await runDownloads([file]);
      applyActiveEngineStack();
    } catch (e) {
      stackError = String(e);
    } finally {
      downloadingFile = null;
    }
  }

  function toggleFirstFrameAsLast(event: Event) {
    generation.videoFirstFrameAsLast = (event.currentTarget as HTMLInputElement).checked;
    generation.saveSettings();
  }

  /**
   * Toggling interpolation on with the pack missing does not flip the switch —
   * it reveals the install prompt. The store flag only ever turns on once the
   * nodes are actually loadable, so a queued video can never reference a node
   * class ComfyUI does not have.
   */
  function toggleRife(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const next = input.checked;
    rifeInstall.error = null;
    if (!next) {
      generation.videoRifeEnabled = false;
      generation.saveSettings();
    } else if (rifeInstall.installed) {
      generation.videoRifeEnabled = true;
      generation.saveSettings();
    } else {
      // Install runs in the background; the checkbox snaps back until it lands.
      void rifeInstall.install().then((ok) => {
        if (!ok) return;
        generation.videoRifeEnabled = true;
        generation.saveSettings();
      });
    }
    input.checked = generation.videoRifeEnabled;
  }

  /**
   * The node pack and the LoRA install independently. Only the pack needs a
   * ComfyUI restart (new Python classes); a LoRA file is picked up by a plain
   * `models.refresh()`, so an already-cloned pack skips the restart entirely.
   */
  async function installTurbo() {
    if (accelerationBusy || progress.isGenerating || !canInstallLocally) return;
    generation.videoAccelerationInstalling = true;
    turboInstalling = true;
    turboInstallError = null;
    const preset = turboPreset;
    const needsPack = !loraPresetSelected && turboInstalled !== true;
    try {
      if (needsPack) {
        turboInstallStep = "clone";
        turboInstallMessage = locale.t("generation.video.turbo_install_starting");
        await installH3Turbo();
      }

      if (installedName(preset.file) === null) {
        turboInstallStep = "lora";
        turboInstallMessage = locale.t("generation.video.turbo_install_downloading");
        await runDownloads([preset.file]);
      }

      if (needsPack) {
        turboInstallStep = "restart";
        turboInstallMessage = locale.t("generation.video.rife_install_restarting");
        connection.connected = false;
        await restartComfyuiAndWait(
          locale.t("generation.video.rife_install_timeout"),
          locale.t("generation.video.rife_install_failed_start"),
        );

        turboInstallStep = "verify";
        turboInstallMessage = locale.t("generation.video.turbo_install_verifying");
        const available = await checkNodeAvailable(TURBO_NODE_CLASS).catch(() => false);
        if (!available) throw new Error(locale.t("generation.video.turbo_install_not_loaded"));
      }

      await loadTurboState();
      const available = loraPresetSelected ? loraPresetNodesReady : turboInstalled;
      if (!available) throw new Error(locale.t("generation.video.turbo_install_not_loaded"));
      if (!loraPresetSelected && (selectedTier !== "custom" || !loraInstalled(generation.videoTurboLora))) {
        generation.videoTurboLora = installedName(H3_TURBO_LORA) ?? H3_TURBO_LORA.filename;
      }
      generation.videoTurboEnabled = true;
      generation.saveSettings();
    } catch (e) {
      turboInstallError = String(e);
      turboInstalled = await checkNodeAvailable(TURBO_NODE_CLASS).catch(() => false);
    } finally {
      await models.refresh();
      turboInstalling = false;
      generation.videoAccelerationInstalling = false;
      turboInstallStep = "";
      turboInstallMessage = "";
    }
  }

  /**
   * Live preview needs taeh3 in models/vae_approx on the connected server.
   * ComfyUI lists that folder directly, so a deleted or moved file re-arms the
   * installer. The file is picked up without a restart.
   */
  let previewTaeInstalled = $state<boolean | null>(null);
  let previewInstalling = $state(false);
  let previewError = $state<string | null>(null);

  async function loadPreviewTaeState() {
    try {
      const wanted = H3_PREVIEW_TAE.filename.toLowerCase();
      previewTaeInstalled = (await getModels(H3_PREVIEW_TAE.category)).some(
        (entry) => (entry.replace(/\\/g, "/").split("/").pop() ?? entry).toLowerCase() === wanted,
      );
    } catch {
      previewTaeInstalled = null;
    }
  }

  $effect(() => {
    if (connection.connected) void loadPreviewTaeState();
    else previewTaeInstalled = null;
  });

  /** Same contract as TeaCache: the store flag only turns on once usable. */
  function toggleLivePreview(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    previewError = null;
    if (!input.checked) {
      generation.videoLivePreview = false;
      generation.saveSettings();
    } else if (previewTaeInstalled) {
      generation.videoLivePreview = true;
      generation.saveSettings();
    } else if (canInstallLocally) {
      void installPreviewTae();
    }
    input.checked = generation.videoLivePreview;
  }

  async function installPreviewTae() {
    // Shares the download rows with the stack and Turbo installers.
    if (previewInstalling || accelerationBusy || downloadingStack || downloadingFile || progress.isGenerating) return;
    previewInstalling = true;
    try {
      await runDownloads([H3_PREVIEW_TAE]);
      await loadPreviewTaeState();
      if (!previewTaeInstalled) throw new Error(locale.t("generation.video.live_preview_not_listed"));
      generation.videoLivePreview = true;
      generation.saveSettings();
    } catch (e) {
      previewError = String(e);
    } finally {
      previewInstalling = false;
    }
  }

  /** Same contract as `toggleTurbo`: the store flag only turns on once usable. */
  function toggleTeacache(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const next = input.checked;
    teacacheInstallError = null;
    if (!next) {
      generation.videoTeacacheEnabled = false;
      generation.saveSettings();
    } else if (teacacheReady) {
      generation.videoTeacacheEnabled = true;
      generation.easycacheEnabled = false;
      generation.saveSettings();
    } else {
      void installTeacache();
    }
    input.checked = generation.videoTeacacheEnabled;
  }

  /**
   * Simpler than `installTurbo`: no adapter file to fetch and no model list to
   * refresh afterwards - cloning the pack and restarting ComfyUI is the whole job.
   */
  async function installTeacache() {
    teacacheInstalling = true;
    teacacheInstallError = null;
    try {
      teacacheInstallStep = "clone";
      teacacheInstallMessage = locale.t("generation.video.teacache_install_starting");
      await installH3Teacache();

      teacacheInstallStep = "restart";
      teacacheInstallMessage = locale.t("generation.video.turbo_install_restarting");
      connection.connected = false;
      await restartComfyuiAndWait(
        locale.t("generation.video.rife_install_timeout"),
        locale.t("generation.video.rife_install_failed_start"),
      );

      teacacheInstallStep = "verify";
      teacacheInstallMessage = locale.t("generation.video.teacache_install_verifying");
      const available = await checkNodeAvailable(TEACACHE_NODE_CLASS).catch(() => false);
      if (!available) throw new Error(locale.t("generation.video.teacache_install_not_loaded"));

      teacacheInstalled = true;
      generation.videoTeacacheEnabled = true;
      generation.easycacheEnabled = false;
      generation.saveSettings();
    } catch (e) {
      teacacheInstallError = String(e);
      teacacheInstalled = await isH3TeacacheInstalled().catch(() => false);
    } finally {
      teacacheInstalling = false;
      teacacheInstallStep = "";
      teacacheInstallMessage = "";
    }
  }

  function setTurboSteps(value: number) {
    const clamped = Math.min(H3_TURBO_MAX_STEPS, Math.max(H3_TURBO_MIN_STEPS, Math.round(value)));
    if (clamped === generation.videoTurboSteps) return;
    generation.videoTurboSteps = clamped;
    generation.saveSettings();
  }

  // Paste into whichever slot the pointer is over, matching ImageEditSettings.
  $effect(() => {
    const el = dropZone;
    if (!el) return;
    const onPaste = async (event: ClipboardEvent) => {
      const slot = pasteSlot;
      if (slot === null) return;
      const target = event.target as HTMLElement;
      if (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)
        return;
      event.preventDefault();
      event.stopImmediatePropagation();
      const bytes = await readClipboardImageSafe();
      if (!bytes) return;
      const blob = new Blob([new Uint8Array(bytes)], { type: "image/png" });
      await uploadToSlot(slot, new File([blob], `${slot}.png`, { type: "image/png" }));
    };
    window.addEventListener("paste", onPaste, { capture: true });
    return () => window.removeEventListener("paste", onPaste, { capture: true });
  });

  function setPreview(key: string, url: string | null) {
    const current = previews[key];
    if (current && current !== url && current.startsWith("blob:")) URL.revokeObjectURL(current);
    previews = { ...previews, [key]: url };
  }

  function setVideoPreview(key: string, url: string | null) {
    const current = videoPreviews[key];
    if (current && current !== url && current.startsWith("blob:")) URL.revokeObjectURL(current);
    videoPreviews = { ...videoPreviews, [key]: url };
  }

  function isVideoFile(file: File): boolean {
    return file.type.startsWith("video/") || /\.(mp4|webm|mov|mkv|m4v|avi)$/i.test(file.name);
  }

  async function uploadToVideoSlot(index: number, file: File) {
    if (!isVideoFile(file)) return;
    if (file.size > MAX_REF_VIDEO_BYTES) {
      videoUploadError = locale.t("generation.video.ref_video_too_large", { maxMb: "64" });
      return;
    }
    const key = `vid${index}`;
    videoUploadError = null;
    setVideoPreview(key, URL.createObjectURL(file));
    uploadingVideoSlot = key;
    try {
      const buffer = await file.arrayBuffer();
      const bytes = Array.from(new Uint8Array(buffer));
      const result = await uploadImageBytes(bytes, file.name, false, undefined);
      generation.videoRefVideos = generation.videoRefVideos.map((current, i) =>
        i === index ? result.name : current,
      );
      generation.saveSettings();
    } catch (e) {
      console.error("Failed to upload reference video:", e);
      videoUploadError = classifyUploadError(String(e));
      setVideoPreview(key, null);
      generation.videoRefVideos = generation.videoRefVideos.map((current, i) =>
        i === index ? null : current,
      );
    } finally {
      uploadingVideoSlot = null;
    }
  }

  function clearVideoSlot(index: number) {
    setVideoPreview(`vid${index}`, null);
    generation.videoRefVideos = generation.videoRefVideos.map((current, i) =>
      i === index ? null : current,
    );
    generation.saveSettings();
  }

  /**
   * Decode and downscale to keep multi-megapixel drops off the wire, reporting
   * the source image's own pixel size as `"W:H"`. The downscale is uniform, so
   * that string still describes the frame's shape and is what the "match image"
   * aspect ratio matches. `null` when the image could not be decoded.
   */
  async function prepareImage(
    file: File,
    maxDimension = 1536,
  ): Promise<{ file: File; aspect: string | null }> {
    const bitmap = await createImageBitmap(file).catch(() => null);
    if (!bitmap) return { file, aspect: null };
    const aspect = `${bitmap.width}:${bitmap.height}`;
    const scale = Math.min(1, maxDimension / Math.max(bitmap.width, bitmap.height));
    if (scale >= 1) {
      bitmap.close();
      return { file, aspect };
    }
    const canvas = document.createElement("canvas");
    canvas.width = Math.round(bitmap.width * scale);
    canvas.height = Math.round(bitmap.height * scale);
    const ctx = canvas.getContext("2d");
    if (!ctx) {
      bitmap.close();
      return { file, aspect };
    }
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    bitmap.close();
    const blob = await new Promise<Blob | null>((resolve) =>
      canvas.toBlob((b) => resolve(b), "image/png"),
    );
    if (!blob) return { file, aspect };
    return {
      file: new File([blob], file.name.replace(/\.[^.]+$/, "") + ".png", { type: "image/png" }),
      aspect,
    };
  }

  function findSlot(key: string): FrameSlot | undefined {
    return slots.find((slot) => slot.key === key);
  }

  /**
   * Classify a raw upload error string. When the error has the
   * `upload_rejected_non_multipart:` prefix set by the Rust client, return
   * a translated, actionable message. All other errors are returned as-is.
   */
  function classifyUploadError(raw: string): string {
    const PREFIX = "upload_rejected_non_multipart:";
    if (raw.startsWith(PREFIX)) {
      const parts = raw.slice(PREFIX.length).split("|");
      const host = parts[0] ?? "";
      const status = parts[1] ?? "415";
      return locale.t("errors.upload_proxy_rejection_inline", { host, status });
    }
    return raw;
  }

  async function uploadToSlot(key: string, file: File) {
    if (!file.type.startsWith("image/")) return;
    const slot = findSlot(key);
    if (!slot) return;
    uploadError = null;
    const { file: prepared, aspect } = await prepareImage(file);
    setPreview(key, URL.createObjectURL(prepared));
    uploadingSlot = key;
    try {
      const buffer = await prepared.arrayBuffer();
      const bytes = Array.from(new Uint8Array(buffer));
      const result = await uploadImageBytes(
        bytes,
        prepared.name,
        generation.videoUseComfyCloud,
        generation.videoUseComfyCloud ? null : undefined,
      );
      slot.assign(result.name);
      slot.assignAspect?.(aspect);
      if (key === "first") {
        generation.videoFirstFramePreviewUrl = null;
        generation.videoExtendSourceFilename = null;
      }
      // A frame the user just supplied is a strong statement about the framing
      // they want, so match it. They can still pick a fixed ratio afterwards.
      if (slot.assignAspect && aspect) generation.videoAspectRatio = "auto";
      generation.saveSettings();
    } catch (e) {
      console.error("Failed to upload video frame:", e);
      uploadError = classifyUploadError(String(e));
      setPreview(key, null);
      slot.assign(null);
      slot.assignAspect?.(null);
    } finally {
      uploadingSlot = null;
    }
  }

  /**
   * Put a gallery image into a frame slot. Deliberately mirrors `uploadToSlot`
   * so the preview thumbnail, aspect match, spinner and error surface behave
   * identically to a dragged file. `setPreview` takes ownership of the object
   * URL and revokes whatever it replaces.
   *
   * The catch is the one place it diverges: `uploadToSlot` previews the local
   * file optimistically before uploading, so it has to undo that on failure.
   * Here nothing is written until the upload succeeds, so a failed pick must
   * leave whatever the slot already held alone.
   */
  async function assignFromGallery(key: string, image: OutputImage) {
    const slot = findSlot(key);
    if (!slot) return;
    uploadError = null;
    uploadingSlot = key;
    try {
      const { name, aspect, previewUrl } = await uploadForVideo(image, "video_frame.png");
      setPreview(key, previewUrl);
      slot.assign(name);
      slot.assignAspect?.(aspect);
      if (key === "first") {
        generation.videoFirstFramePreviewUrl = null;
        generation.videoExtendSourceFilename = null;
      }
      if (slot.assignAspect && aspect) generation.videoAspectRatio = "auto";
      generation.saveSettings();
    } catch (e) {
      console.error("Failed to assign gallery image to video frame:", e);
      uploadError = classifyUploadError(String(e));
    } finally {
      uploadingSlot = null;
    }
  }

  /** Fill the free reference slots in order from a multi-pick. */
  async function assignRefsFromGallery(images: OutputImage[]) {
    uploadError = null;
    for (const image of images) {
      const index = generation.videoRefImages.findIndex((slot) => !slot);
      if (index === -1) break;
      const key = `ref${index}`;
      uploadingSlot = key;
      try {
        const { name, previewUrl } = await uploadForVideo(image, "video_reference.png");
        setPreview(key, previewUrl);
        generation.videoRefImages = generation.videoRefImages.map((current, i) =>
          i === index ? name : current,
        );
      } catch (e) {
        console.error("Failed to assign gallery image to video reference:", e);
        uploadError = classifyUploadError(String(e));
        break;
      } finally {
        uploadingSlot = null;
      }
    }
    generation.saveSettings();
  }

  function clearSlot(key: string) {
    setPreview(key, null);
    const slot = findSlot(key);
    slot?.assign(null);
    slot?.assignAspect?.(null);
    if (key === "first") {
      generation.videoFirstFramePreviewUrl = null;
      generation.videoExtendSourceFilename = null;
    }
    generation.saveSettings();
  }

  async function uploadS2vAudio(file: File) {
    audioUploadError = null;
    const okExt = /\.(wav|mp3|ogg|flac|m4a|aac|opus|webm)$/i.test(file.name);
    if (!file.type.startsWith("audio/") && !okExt) {
      audioUploadError = locale.t("generation.video.wan_s2v_audio_tip");
      return;
    }
    if (file.size > MAX_REF_VIDEO_BYTES) {
      audioUploadError = locale.t("generation.video.wan_s2v_audio_too_large", { maxMb: 64 });
      return;
    }
    const prevUrl = generation.videoAudioPreviewUrl;
    const nextUrl = URL.createObjectURL(file);
    if (prevUrl && prevUrl.startsWith("blob:")) URL.revokeObjectURL(prevUrl);
    generation.videoAudioPreviewUrl = nextUrl;
    uploadingAudio = true;
    try {
      const buffer = await file.arrayBuffer();
      const bytes = Array.from(new Uint8Array(buffer));
      const res = await uploadAudioBytes(bytes, file.name);
      generation.videoAudioInput = res.name;
      generation.saveSettings();
    } catch (e) {
      console.error("Failed to upload S2V audio:", e);
      audioUploadError = classifyUploadError(String(e));
      if (generation.videoAudioPreviewUrl?.startsWith("blob:")) {
        URL.revokeObjectURL(generation.videoAudioPreviewUrl);
      }
      generation.videoAudioPreviewUrl = null;
      generation.videoAudioInput = null;
    } finally {
      uploadingAudio = false;
    }
  }

  function clearS2vAudio() {
    if (generation.videoAudioPreviewUrl?.startsWith("blob:")) {
      URL.revokeObjectURL(generation.videoAudioPreviewUrl);
    }
    generation.videoAudioPreviewUrl = null;
    generation.videoAudioInput = null;
    audioUploadError = null;
    generation.saveSettings();
  }

  function setContextLength(raw: number) {
    const snapped = isLtx
      ? snapLtxContextLength(raw)
      : isWan
        ? snapWanContextLength(raw)
        : snapH3ContextLength(raw);
    generation.videoContextLength = snapped;
    generation.videoContextOverlap = isLtx
      ? snapLtxContextOverlap(generation.videoContextOverlap, snapped)
      : isWan
        ? snapWanContextOverlap(generation.videoContextOverlap, snapped)
        : snapH3ContextOverlap(generation.videoContextOverlap, snapped);
    generation.saveSettings();
  }

  function setContextOverlap(raw: number) {
    generation.videoContextOverlap = isLtx
      ? snapLtxContextOverlap(raw, ctxLength)
      : isWan
        ? snapWanContextOverlap(raw, ctxLength)
        : snapH3ContextOverlap(raw, ctxLength);
    generation.saveSettings();
  }

  function setVariant(variant: VideoVariant) {
    generation.videoVariant = variant;
    // ref2va sends no first/last frame, so there is nothing left to match.
    if (variant !== "fl2va" && generation.videoAspectRatio === "auto")
      generation.videoAspectRatio = "16:9";
    generation.coerceComfyVideoSettings();
    generation.saveSettings();
  }
</script>

<div class="space-y-3" bind:this={dropZone}>
  <!-- Local Video Engine -->
  <div>
    <span class="block text-xs text-neutral-400 mb-1.5">
      {locale.t("generation.video.engine")}
      <InfoTip text={locale.t("generation.video.engine_tip")} />
    </span>
    <div class="grid grid-cols-2 gap-1.5">
      {#each [
        { id: "minimax_h3", labelKey: "generation.video.engine_h3" },
        { id: "ltx25", labelKey: "generation.video.engine_ltx25" },
        { id: "wan22", labelKey: "generation.video.engine_wan22" },
        { id: "pan2", labelKey: "generation.video.engine_pan2" },
      ] as const as eng (eng.id)}
        <button
          type="button"
          class="rounded-lg border px-2 py-2 text-center text-xs font-medium transition-colors {generation.videoEngine ===
          eng.id
            ? 'border-indigo-500 bg-indigo-500/15 text-indigo-100'
            : 'border-neutral-700 bg-neutral-800/40 text-neutral-300 hover:border-neutral-600'}"
          onclick={() => selectEngine(eng.id)}
        >
          {locale.t(eng.labelKey)}
        </button>
      {/each}
    </div>
  </div>

  {#if isH3}
  <!-- Variant -->
  <div>
    <span class="block text-xs text-neutral-400 mb-1.5">
      {locale.t("generation.video.variant")}
      <InfoTip text={locale.t("generation.video.variant_tip")} />
    </span>
    <div class="grid grid-cols-2 gap-2">
      {#each variants as variant (variant.id)}
        <button
          type="button"
          class="rounded-lg border px-3 py-2 text-left transition-colors {generation.videoVariant ===
          variant.id
            ? 'border-indigo-500 bg-indigo-500/10'
            : 'border-neutral-700 bg-neutral-800/40 hover:border-neutral-600'}"
          onclick={() => setVariant(variant.id)}
        >
          <span class="block text-xs font-medium text-neutral-100">{locale.t(variant.labelKey)}</span>
          <span class="block text-[11px] leading-tight text-neutral-500 mt-0.5">
            {locale.t(variant.descKey)}
          </span>
        </button>
      {/each}
    </div>
  </div>
  {:else if isWan}
  <!-- Wan 2.2 Mode & Dual-Expert toggle -->
  <div class="space-y-2">
    <span class="block text-xs text-neutral-400">
      {locale.t("generation.video.variant")}
      <InfoTip text={locale.t("generation.video.wan_mode_tip")} />
    </span>
    <div class="grid grid-cols-2 gap-1.5">
      {#each [
        { id: "t2v", labelKey: "generation.video.wan_mode_t2v" },
        { id: "i2v", labelKey: "generation.video.wan_mode_i2v" },
        { id: "ti2v_5b", labelKey: "generation.video.wan_mode_ti2v_5b" },
        { id: "s2v", labelKey: "generation.video.wan_mode_s2v" },
      ] as const as wm (wm.id)}
        <button
          type="button"
          class="rounded-lg border px-2 py-2 text-center text-xs font-medium transition-colors {generation.videoWanMode ===
          wm.id
            ? 'border-indigo-500 bg-indigo-500/15 text-indigo-100'
            : 'border-neutral-700 bg-neutral-800/40 text-neutral-300 hover:border-neutral-600'}"
          onclick={() => selectWanMode(wm.id)}
        >
          {locale.t(wm.labelKey)}
        </button>
      {/each}
    </div>
    {#if generation.videoWanMode !== "ti2v_5b" && generation.videoWanMode !== "s2v"}
      <label class="flex items-center gap-2 text-xs text-neutral-300 cursor-pointer select-none">
        <input
          type="checkbox"
          checked={generation.videoWanDualExpert}
          onchange={(e) => {
            generation.videoWanDualExpert = (e.currentTarget as HTMLInputElement).checked;
            applyWanStack();
            generation.saveSettings();
          }}
          class="h-4 w-4 accent-indigo-500 rounded"
        />
        <span>
          {locale.t("generation.video.wan_dual_expert")}
          <InfoTip text={locale.t("generation.video.wan_dual_expert_tip")} />
        </span>
      </label>
    {/if}
  </div>
  {/if}

  {#if isComfyCloud}
    <div class="rounded-lg border border-indigo-500/30 bg-indigo-500/5 p-3 space-y-2.5">
      <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
        <span class="font-medium text-indigo-200">{locale.t("generation.video.comfy_cloud_gpu_option")}</span>
        <div class="flex items-center gap-2 text-[11px]">
          <span class="text-neutral-300">
            {locale.t("generation.video.comfy_balance", {
              amount: formatUsd(comfyCredits.status?.effective_balance_usd ?? 0),
            })}
          </span>
          <a
            href={COMFY_CREDITS_URL}
            target="_blank"
            rel="noopener noreferrer"
            class="text-indigo-300 underline hover:text-indigo-200"
          >
            {locale.t("prompt_assistant.comfy_buy_credits")}
          </a>
        </div>
      </div>

      <div class="grid grid-cols-2 gap-2">
        <div>
          <label class="block text-[11px] text-neutral-400 mb-1" for="comfy-video-model">
            {locale.t("generation.video.comfy_model")}
          </label>
          <select
            id="comfy-video-model"
            value={generation.videoComfyModel}
            onchange={(e) => {
              const next = (e.currentTarget as HTMLSelectElement).value;
              const match = COMFY_VIDEO_MODELS.find((m) => m.id === next);
              if (match) generation.setVideoComfyModel(match.id);
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each COMFY_VIDEO_MODELS as model (model.id)}
              <option value={model.id}>{model.label}</option>
            {/each}
          </select>
        </div>

        <div>
          <label class="block text-[11px] text-neutral-400 mb-1" for="comfy-video-resolution">
            {locale.t("generation.video.comfy_resolution")}
          </label>
          <select
            id="comfy-video-resolution"
            value={generation.videoComfyResolution}
            onchange={(e) => {
              generation.videoComfyResolution = (e.currentTarget as HTMLSelectElement).value;
              generation.coerceComfyVideoSettings();
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each comfySpec.resolutions as res (res)}
              <option value={res}>{res}</option>
            {/each}
          </select>
        </div>
      </div>

      {#if comfySpec.supportsAudio}
        <label class="flex items-center justify-between gap-2 text-xs text-neutral-300 cursor-pointer select-none">
          <span>
            {locale.t("generation.comfy_partner.audio")}
            <InfoTip text={locale.t("generation.comfy_partner.audio_tip")} />
          </span>
          <input
            type="checkbox"
            checked={generation.videoComfyAudio}
            onchange={(e) => {
              generation.videoComfyAudio = (e.currentTarget as HTMLInputElement).checked;
              generation.saveSettings();
            }}
            class="h-4 w-4 accent-indigo-500"
          />
        </label>
      {/if}

      <div class="flex flex-wrap items-center justify-between gap-2 text-[11px] text-neutral-400">
        <span>
          {comfyCostUsd !== null
            ? locale.t("generation.video.comfy_cost_estimate", { amount: formatUsd(comfyCostUsd) })
            : locale.t("generation.video.comfy_cost_gpu_sec")}
        </span>
        {#if generation.videoVariant === "ref2va"}
          <span class="text-neutral-500">{locale.t("generation.video.comfy_ref_hint")}</span>
        {/if}
      </div>
    </div>
  {/if}

  <!-- Duration -->
  <div use:scrollCapture>
    <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
      <span>
        {locale.t("generation.video.duration")}
        <InfoTip text={locale.t("generation.video.duration_tip")} />
      </span>
      {#if !isComfyCloud || !comfySpec.durationOptions?.length}
        <EditableValue
          value={generation.videoDurationSeconds}
          min={durationMin}
          max={durationMax}
          step={durationStep}
          decimals={isComfyCloud ? 0 : 1}
          suffix="s"
          onchange={(v) => {
            generation.videoDurationSeconds = isComfyCloud ? Math.round(v) : v;
            generation.saveSettings();
          }}
        />
      {/if}
    </label>
    {#if isComfyCloud && comfySpec.durationOptions?.length}
      <div class="grid grid-cols-3 gap-1.5">
        {#each comfySpec.durationOptions as sec (sec)}
          {@const active = snapComfyVideoDuration(generation.videoComfyModel, generation.videoDurationSeconds) === sec}
          <button
            type="button"
            class="rounded-lg border px-2 py-1.5 text-xs font-medium transition-colors {active
              ? 'border-indigo-500 bg-indigo-500/15 text-indigo-200'
              : 'border-neutral-700 bg-neutral-800/60 text-neutral-300 hover:border-neutral-600'}"
            onclick={() => {
              generation.videoDurationSeconds = sec;
              generation.saveSettings();
            }}
          >
            {sec}s
          </button>
        {/each}
      </div>
    {:else}
      <input
        type="range"
        bind:value={generation.videoDurationSeconds}
        onchange={() => generation.saveSettings()}
        min={durationMin}
        max={durationMax}
        step={durationStep}
        class="w-full accent-indigo-500"
      />
    {/if}
    {#if !isComfyCloud}
      <p class="text-[11px] text-neutral-500 mt-1">
        {locale.t("generation.video.frame_count", {
          frames: generation.videoFrameLength,
          fps: generation.videoFps,
        })}
      </p>
    {/if}
  </div>

  <!-- Geometry -->
  <div>
    <label class="block text-xs text-neutral-400 mb-1" for="video-aspect-ratio">
      {locale.t("generation.video.aspect_ratio")}
    </label>
    <select
      id="video-aspect-ratio"
      value={generation.videoAspectRatio}
      onchange={(e) => {
        generation.videoAspectRatio = (e.currentTarget as HTMLSelectElement)
          .value as VideoAspectRatio;
        generation.saveSettings();
      }}
      class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
    >
      {#if showsFrameSlots}
        <option value="auto">{locale.t("generation.video.aspect_ratio_auto")}</option>
      {/if}
      {#each (isComfyCloud ? comfySpec.aspectRatios : H3_ASPECT_RATIOS) as ratio (ratio)}
        <option value={ratio}>{ratio}</option>
      {/each}
    </select>
  </div>

  {#if !isComfyCloud}
    <!-- Pixel budget. A slider rather than a preset list: every 0.1 MP step is a
         different resolution once snapped to 32, and the budget a given card can
         carry sits wherever the VRAM assessment below puts it. -->
    <div use:scrollCapture>
      <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
        <span>
          {locale.t("generation.video.megapixels")}
          <InfoTip text={locale.t("generation.video.megapixels_tip")} />
        </span>
        <EditableValue
          value={generation.videoMegapixels}
          min={H3_MIN_MEGAPIXELS}
          max={H3_MAX_MEGAPIXELS}
          step={H3_MEGAPIXEL_STEP}
          decimals={1}
          suffix=" MP"
          onchange={(v) => {
            generation.videoMegapixels = clampH3Megapixels(v);
            generation.saveSettings();
          }}
        />
      </label>
      <input
        type="range"
        bind:value={generation.videoMegapixels}
        onchange={() => generation.saveSettings()}
        min={H3_MIN_MEGAPIXELS}
        max={H3_MAX_MEGAPIXELS}
        step={H3_MEGAPIXEL_STEP}
        class="w-full accent-indigo-500"
      />
    </div>
    <p class="text-[11px] text-neutral-500 -mt-1">
      {locale.t("generation.video.resolution", {
        width: dimensions.width,
        height: dimensions.height,
      })}
    </p>
  {/if}
  {#if generation.videoAspectRatio === "auto"}
    <p class="text-[11px] text-neutral-500 -mt-1">
      {generation.videoFrameAspect
        ? locale.t("generation.video.aspect_ratio_auto_hint", {
            source: generation.videoFrameAspect.replace(":", " x "),
          })
        : locale.t("generation.video.aspect_ratio_auto_empty")}
    </p>
  {/if}

  <!-- Seed. Video shares `generation.seed` with image generation, but had no
       control here to see or reset it, so a fixed seed picked up elsewhere
       (typed in, "Use Last", a PNG metadata import) silently stuck to every
       video generated afterwards with no way to tell why (#minimal repro: any
       non "-1" value in the store never surfaces in this panel). -->
  <div>
    <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
      <span>{locale.t('generation.sampler.seed')}<InfoTip text={locale.t('generation.sampler.seed_tip')} /></span>
      <div class="flex items-center gap-1">
        {#if progress.lastCompletedSeed != null}
          <button
            class="text-[10px] px-1.5 py-0.5 rounded bg-neutral-700 text-neutral-300 hover:bg-neutral-600 transition-colors"
            onclick={() => {
              generation.seed = progress.lastCompletedSeed!;
              generation.saveSettings();
            }}
            title={locale.t('generation.sampler.seed_use_last_tip')}
          >
            {locale.t('generation.sampler.seed_use_last')}
          </button>
        {/if}
        <button
          class="text-[10px] px-1.5 py-0.5 rounded {randomSeed
            ? 'bg-indigo-600 text-white'
            : 'bg-neutral-700 text-neutral-300'} transition-colors"
          onclick={() => {
            generation.seed = randomSeed ? (progress.lastCompletedSeed ?? "0") : "-1";
            generation.saveSettings();
          }}
        >
          {locale.t('generation.sampler.seed_random')}
        </button>
      </div>
    </label>
    <input
      type="text"
      inputmode="numeric"
      value={randomSeed ? '' : generation.seed}
      placeholder={locale.t('generation.sampler.random_display')}
      oninput={(e) => {
        const digits = e.currentTarget.value.replace(/\D/g, '');
        if (e.currentTarget.value !== digits) e.currentTarget.value = digits;
        generation.seed = digits === '' ? "-1" : digits;
        generation.saveSettings();
      }}
      class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
    />
  </div>

  <!-- This estimates the model and frame budget without CPU offloading, not a
       minimum card size or measured free memory. Custom stacks can run below
       this estimate. Both tiers are advisory and never block generation. -->
  {#if !isComfyCloud && isH3 && (vramVerdict === "tight" || vramVerdict === "over")}
    <div class="flex items-start gap-2 rounded-lg border px-3 py-2 text-xs {vramBannerClass}">
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4 h-4 shrink-0 mt-px"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <circle cx="12" cy="12" r="10" />
        <line x1="12" y1="16" x2="12" y2="12" />
        <line x1="12" y1="8" x2="12.01" y2="8" />
      </svg>
      <div class="flex flex-col gap-1">
        <span>
          {locale.t(
            vramVerdict === "over"
              ? "generation.video.vram_warning"
              : "generation.video.vram_warning_tight",
            {
              detected: (detectedVramGb ?? 0).toFixed(1),
              usable: (usableVramGb ?? 0).toFixed(1),
              required: estimatedVramGb.toFixed(1),
            },
          )}
        </span>
        {#if nvfp4Emulated}
          <span>{locale.t("generation.video.vram_nvfp4_emulated")}</span>
        {/if}
        {#if showSuggestion}
          <button
            class="self-start underline underline-offset-2 hover:no-underline"
            onclick={() => {
              generation.videoMegapixels = suggestedMegapixels ?? generation.videoMegapixels;
              generation.saveSettings();
            }}
          >
            {locale.t("generation.video.vram_suggest", {
              megapixels: (suggestedMegapixels ?? 0).toFixed(1),
            })}
          </button>
        {/if}
      </div>
    </div>
  {/if}

  <!-- VRAM Mode "high" note - amber rather than red: the slowdown is measured,
       but it is a setting the user can undo in one click, not a failure -->
  {#if !isComfyCloud && isH3 && highVramWarning}
    <div
      class="flex items-start gap-2 rounded-lg border border-amber-600/50 bg-amber-900/20 px-3 py-2 text-xs text-amber-200"
    >
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="w-4 h-4 shrink-0 mt-px"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <circle cx="12" cy="12" r="10" />
        <line x1="12" y1="16" x2="12" y2="12" />
        <line x1="12" y1="8" x2="12.01" y2="8" />
      </svg>
      <span>
        {locale.t("generation.video.highvram_warning", {
          model: modelGb.toFixed(1),
          detected: (detectedVramGb ?? 0).toFixed(1),
        })}
      </span>
    </div>
  {/if}

  {#if slots.length > 0}
  <!-- Frame / reference slots -->
  <div class="space-y-2">
    <span class="block text-xs text-neutral-400">
      {isH3 && generation.videoVariant === "ref2va"
        ? locale.t("generation.video.ref_images")
        : locale.t("generation.video.frames")}
      <InfoTip
        text={isH3 && generation.videoVariant === "ref2va"
          ? locale.t("generation.video.ref_images_tip")
          : locale.t("generation.video.frames_tip")}
      />
    </span>

    {#if isH3 && generation.videoVariant === "ref2va" && generation.videoRefImageFilenames.length === 0 && (isComfyCloud || generation.videoRefVideoFilenames.length === 0)}
      <p class="text-[11px] text-amber-300">
        {locale.t(isComfyCloud ? "generation.video.ref_required" : "generation.video.ref_required_media")}
      </p>
    {:else if isWan && generation.videoWanMode === "i2v" && !(generation.videoFirstFrame && generation.videoFirstFrame.trim())}
      <p class="text-[11px] text-amber-300">{locale.t("generation.video.wan_i2v_first_required")}</p>
    {/if}

    {#if isH3 && generation.videoVariant === "ref2va" && refSlotsFree > 0}
      <button
        type="button"
        class="w-full px-3 py-1.5 rounded-lg border border-neutral-700 text-[11px] text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 transition-colors"
        onclick={() => (refPickerOpen = true)}
      >
        {locale.t("generation.video.choose_from_gallery")}
      </button>
    {/if}

    <div class="grid grid-cols-2 gap-2">
      {#each slots as slot (slot.key)}
        {@const preview = previews[slot.key]}
        <div>
          <span class="text-[11px] text-neutral-500 block mb-1">{slot.label}</span>
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            role="button"
            tabindex="0"
            class="relative rounded-lg border border-dashed bg-neutral-800/40 min-h-[88px] flex flex-col items-center justify-center p-2 transition-colors {dropSlot ===
            slot.key
              ? 'border-indigo-500 bg-indigo-500/10'
              : 'border-neutral-600 hover:border-neutral-500'}"
            onmouseenter={() => (pasteSlot = slot.key)}
            onmouseleave={() => {
              if (pasteSlot === slot.key) pasteSlot = null;
            }}
            ondragenter={(e) => {
              e.preventDefault();
              dropSlot = slot.key;
            }}
            ondragover={(e) => e.preventDefault()}
            ondragleave={() => {
              if (dropSlot === slot.key) dropSlot = null;
            }}
            ondrop={async (e) => {
              e.preventDefault();
              dropSlot = null;
              const file = e.dataTransfer?.files?.[0];
              if (file) await uploadToSlot(slot.key, file);
            }}
          >
            {#if preview || slot.filename}
              {#if preview}
                <img src={preview} alt="" class="max-h-24 rounded object-contain mb-1.5" />
              {:else}
                <p class="text-[11px] text-neutral-500 mb-1.5 text-center break-all">
                  {slot.filename}
                </p>
              {/if}
              <button
                type="button"
                class="text-[11px] text-red-400 hover:text-red-300"
                onclick={() => clearSlot(slot.key)}
              >
                {locale.t("common.remove")}
              </button>
            {:else}
              <p class="text-[11px] text-neutral-500 text-center">
                {locale.t("generation.image_edit.drop_hint")}
                <label class="text-indigo-400 hover:text-indigo-300 cursor-pointer ml-1">
                  {locale.t("generation.image_edit.upload_prompt")}
                  <input
                    type="file"
                    accept="image/*"
                    class="hidden"
                    onchange={async (e) => {
                      const file = (e.currentTarget as HTMLInputElement).files?.[0];
                      if (file) await uploadToSlot(slot.key, file);
                    }}
                  />
                </label>
                <button
                  type="button"
                  class="text-indigo-400 hover:text-indigo-300 ml-1"
                  onclick={(e) => {
                    e.stopPropagation();
                    pickerSlot = slot.key;
                  }}
                >
                  {locale.t("generation.video.choose_from_gallery")}
                </button>
              </p>
            {/if}
            {#if uploadingSlot === slot.key}
              <div
                class="absolute inset-0 flex items-center justify-center bg-neutral-900/70 rounded-lg"
              >
                <div
                  class="w-5 h-5 border-2 border-indigo-400 border-t-transparent rounded-full animate-spin"
                ></div>
              </div>
            {/if}
          </div>
        </div>
      {/each}
    </div>

    {#if uploadError}
      <p class="text-[11px] text-red-400">{uploadError}</p>
    {/if}

    {#if showsLastFrameSlot}
      <div class="flex items-center gap-2">
        <input
          type="checkbox"
          id="video-first-frame-as-last"
          checked={generation.videoFirstFrameAsLast}
          class="w-4 h-4 accent-indigo-500 rounded"
          onchange={toggleFirstFrameAsLast}
        />
        <label for="video-first-frame-as-last" class="text-xs text-neutral-400">
          {locale.t("generation.video.first_frame_as_last")}<InfoTip
            text={locale.t("generation.video.first_frame_as_last_tip")}
          />
        </label>
      </div>
      {#if generation.videoFirstFrameAsLast}
        <p class="text-[11px] {generation.videoFirstFrame ? 'text-neutral-500' : 'text-amber-300'}">
          {generation.videoFirstFrame
            ? locale.t("generation.video.first_frame_as_last_hint")
            : locale.t("generation.video.first_frame_as_last_needs_first")}
        </p>
      {/if}
    {/if}
  </div>
  {/if}

  {#if isWanS2v}
  <!-- Wan 2.2 S2V audio input -->
  <div class="space-y-2">
    <span class="block text-xs text-neutral-400">
      {locale.t("generation.video.wan_s2v_audio")}
      <InfoTip text={locale.t("generation.video.wan_s2v_audio_tip")} />
    </span>
    {#if !(generation.videoAudioInput && generation.videoAudioInput.trim())}
      <p class="text-[11px] text-amber-300">{locale.t("generation.video.wan_s2v_audio_required")}</p>
    {/if}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="relative rounded-lg border border-dashed bg-neutral-800/40 min-h-[72px] flex flex-col items-center justify-center p-2.5 transition-colors {dropAudio
        ? 'border-indigo-500 bg-indigo-500/10'
        : 'border-neutral-600 hover:border-neutral-500'}"
      ondragenter={(e) => {
        e.preventDefault();
        dropAudio = true;
      }}
      ondragover={(e) => e.preventDefault()}
      ondragleave={() => {
        dropAudio = false;
      }}
      ondrop={async (e) => {
        e.preventDefault();
        dropAudio = false;
        const file = e.dataTransfer?.files?.[0];
        if (file) await uploadS2vAudio(file);
      }}
    >
      {#if generation.videoAudioInput || generation.videoAudioPreviewUrl}
        {#if generation.videoAudioPreviewUrl}
          <audio controls src={generation.videoAudioPreviewUrl} class="w-full h-8 mb-1.5"></audio>
        {/if}
        {#if generation.videoAudioInput}
          <p class="text-[11px] text-neutral-400 mb-1 break-all text-center">
            {generation.videoAudioInput}
          </p>
        {/if}
        <button
          type="button"
          class="text-[11px] text-red-400 hover:text-red-300"
          onclick={clearS2vAudio}
        >
          {locale.t("common.remove")}
        </button>
      {:else}
        <p class="text-[11px] text-neutral-500 text-center">
          {locale.t("generation.video.wan_s2v_audio_drop")}
          <label class="text-indigo-400 hover:text-indigo-300 cursor-pointer ml-1">
            {locale.t("generation.video.wan_s2v_audio_upload")}
            <input
              type="file"
              accept="audio/*,.wav,.mp3,.ogg,.flac,.m4a,.aac,.opus,.webm"
              class="hidden"
              onchange={async (e) => {
                const file = (e.currentTarget as HTMLInputElement).files?.[0];
                if (file) await uploadS2vAudio(file);
              }}
            />
          </label>
        </p>
      {/if}
      {#if uploadingAudio}
        <div class="absolute inset-0 flex items-center justify-center bg-neutral-900/70 rounded-lg">
          <Spinner size="h-5 w-5 text-indigo-400" />
        </div>
      {/if}
    </div>
    {#if audioUploadError}
      <p class="text-[11px] text-red-400">{audioUploadError}</p>
    {/if}
  </div>
  {/if}

  {#if isH3 && generation.videoVariant === "ref2va" && !isComfyCloud}
  <!-- Reference video slots -->
  <div class="space-y-2">
    <span class="block text-xs text-neutral-400">
      {locale.t("generation.video.ref_videos")}<InfoTip
        text={locale.t("generation.video.ref_videos_tip")}
      />
    </span>

    <div class="grid grid-cols-2 gap-2">
      {#each Array.from({ length: visibleRefVideoSlots }, (_, index) => index) as index (index)}
        {@const key = `vid${index}`}
        {@const filename = generation.videoRefVideos[index] ?? null}
        {@const preview = videoPreviews[key]}
        <div>
          <span class="text-[11px] text-neutral-500 block mb-1">
            {locale.t("generation.video.ref_video_slot", { index: index + 1 })}
          </span>
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            role="button"
            tabindex="0"
            class="relative rounded-lg border border-dashed bg-neutral-800/40 min-h-[88px] flex flex-col items-center justify-center p-2 transition-colors {dropVideoSlot ===
            key
              ? 'border-indigo-500 bg-indigo-500/10'
              : 'border-neutral-600 hover:border-neutral-500'}"
            ondragenter={(e) => {
              e.preventDefault();
              dropVideoSlot = key;
            }}
            ondragover={(e) => e.preventDefault()}
            ondragleave={() => {
              if (dropVideoSlot === key) dropVideoSlot = null;
            }}
            ondrop={async (e) => {
              e.preventDefault();
              dropVideoSlot = null;
              const file = e.dataTransfer?.files?.[0];
              if (file) await uploadToVideoSlot(index, file);
            }}
          >
            {#if preview || filename}
              {#if preview}
                <video
                  src={preview}
                  muted
                  playsinline
                  controls
                  class="max-h-24 w-full rounded object-contain mb-1.5"
                ></video>
              {:else}
                <p class="text-[11px] text-neutral-500 mb-1.5 text-center break-all">
                  {filename}
                </p>
              {/if}
              <button
                type="button"
                class="text-[11px] text-red-400 hover:text-red-300"
                onclick={() => clearVideoSlot(index)}
              >
                {locale.t("common.remove")}
              </button>
            {:else}
              <p class="text-[11px] text-neutral-500 text-center">
                {locale.t("generation.video.ref_video_drop")}
                <label class="text-indigo-400 hover:text-indigo-300 cursor-pointer ml-1">
                  {locale.t("generation.image_edit.upload_prompt")}
                  <input
                    type="file"
                    accept="video/*,.mp4,.webm,.mov,.mkv,.m4v,.avi"
                    class="hidden"
                    onchange={async (e) => {
                      const file = (e.currentTarget as HTMLInputElement).files?.[0];
                      if (file) await uploadToVideoSlot(index, file);
                    }}
                  />
                </label>
              </p>
            {/if}
            {#if uploadingVideoSlot === key}
              <div
                class="absolute inset-0 flex items-center justify-center bg-neutral-900/70 rounded-lg"
              >
                <div
                  class="w-5 h-5 border-2 border-indigo-400 border-t-transparent rounded-full animate-spin"
                ></div>
              </div>
            {/if}
          </div>
        </div>
      {/each}
    </div>

    {#if videoUploadError}
      <p class="text-[11px] text-red-400">{videoUploadError}</p>
    {/if}

    {#if generation.videoRefVideoFilenames.length > 0}
      <div class="flex items-center gap-2">
        <input
          type="checkbox"
          id="video-ref-video-audio"
          checked={generation.videoRefVideoAudio}
          class="w-4 h-4 accent-indigo-500 rounded"
          onchange={(e) => {
            generation.videoRefVideoAudio = (e.currentTarget as HTMLInputElement).checked;
            generation.saveSettings();
          }}
        />
        <label for="video-ref-video-audio" class="text-xs text-neutral-400">
          {locale.t("generation.video.ref_video_audio")}<InfoTip
            text={locale.t("generation.video.ref_video_audio_tip")}
          />
        </label>
      </div>
    {/if}
  </div>
  {/if}

  {#if !isComfyCloud}
  <!-- Frame interpolation (RIFE) -->
  <div class="space-y-2">
    <div class="flex items-center gap-2">
      <input
        type="checkbox"
        id="video-rife-enabled"
        checked={generation.videoRifeEnabled}
        disabled={rifeInstall.installing || generation.videoAccelerationInstalling}
        class="w-4 h-4 accent-indigo-500 rounded disabled:opacity-50"
        onchange={toggleRife}
      />
      <label for="video-rife-enabled" class="text-xs text-neutral-400">
        {locale.t("generation.video.rife")}<InfoTip text={locale.t("generation.video.rife_tip")} />
      </label>
    </div>

    {#if generation.videoRifeEnabled}
      <p class="text-[11px] text-neutral-500">
        {locale.t("generation.video.rife_on_hint", {
          fps: String(interpolatedFps(generation.videoFps, generation.videoRifeMultiplier)),
        })}
      </p>

      <div class="mt-2 flex items-center gap-2">
        <span class="text-xs text-neutral-400" title={locale.t("generation.video.interp_engine_tip")}>
          {locale.t("generation.video.interp_engine")}
        </span>
        <div class="flex rounded-lg overflow-hidden border border-neutral-700">
          {#each [["rife", "RIFE"], ["gmfss", "GMFSS"]] as const as [value, label] (value)}
            <button
              type="button"
              class="px-2 py-1 text-xs"
              class:bg-neutral-700={generation.videoInterpEngine === value}
              class:text-neutral-100={generation.videoInterpEngine === value}
              class:text-neutral-400={generation.videoInterpEngine !== value}
              onclick={() => {
                generation.videoInterpEngine = value;
                generation.saveSettings();
              }}
            >
              {label}
            </button>
          {/each}
        </div>
      </div>
      {#if generation.videoInterpEngine === "gmfss"}
        <p class="mt-1 text-[11px] text-neutral-500">{locale.t("generation.video.gmfss_note")}</p>
      {/if}

      <div class="mt-2 flex items-center gap-2">
        <span class="text-xs text-neutral-400" title={locale.t("generation.video.rife_multiplier_tip")}>
          {locale.t("generation.video.rife_multiplier")}
        </span>
        <div class="flex rounded-lg overflow-hidden border border-neutral-700">
          {#each RIFE_MULTIPLIERS as factor (factor)}
            <button
              type="button"
              class="px-2 py-1 text-xs"
              class:bg-neutral-700={generation.videoRifeMultiplier === factor}
              class:text-neutral-100={generation.videoRifeMultiplier === factor}
              class:text-neutral-400={generation.videoRifeMultiplier !== factor}
              onclick={() => {
                generation.videoRifeMultiplier = factor;
                generation.saveSettings();
              }}
            >
              {factor}x
            </button>
          {/each}
        </div>
      </div>

      <!-- Scale/fast/ensemble are RIFE-arch knobs; the GMFSS node has none of them. -->
      {#if generation.videoInterpEngine === "rife"}
      <details class="mt-2">
        <summary class="text-xs text-neutral-400 cursor-pointer select-none">
          {locale.t("generation.video.rife_advanced")}
        </summary>
        <div class="mt-2 flex flex-col gap-2 pl-1">
          <label class="flex items-center gap-2 text-xs text-neutral-400">
            <span title={locale.t("generation.video.rife_scale_tip")}>
              {locale.t("generation.video.rife_scale")}
            </span>
            <select
              class="bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1 text-xs text-neutral-100"
              value={generation.videoRifeScaleFactor}
              onchange={(e) => {
                generation.videoRifeScaleFactor = Number(e.currentTarget.value);
                generation.saveSettings();
              }}
            >
              {#each RIFE_SCALE_FACTORS as scale (scale)}
                <option value={scale}>{scale}</option>
              {/each}
            </select>
          </label>

          <label class="flex items-center gap-2 text-xs text-neutral-400">
            <input
              type="checkbox"
              class="accent-[var(--theme-accent-500)]"
              checked={generation.videoRifeFastMode}
              onchange={(e) => {
                generation.videoRifeFastMode = e.currentTarget.checked;
                generation.saveSettings();
              }}
            />
            <span title={locale.t("generation.video.rife_fast_mode_tip")}>
              {locale.t("generation.video.rife_fast_mode")}
            </span>
          </label>

          <label class="flex items-center gap-2 text-xs text-neutral-400">
            <input
              type="checkbox"
              class="accent-[var(--theme-accent-500)]"
              checked={generation.videoRifeEnsemble}
              onchange={(e) => {
                generation.videoRifeEnsemble = e.currentTarget.checked;
                generation.saveSettings();
              }}
            />
            <span title={locale.t("generation.video.rife_ensemble_tip")}>
              {locale.t("generation.video.rife_ensemble")}
            </span>
          </label>
        </div>
      </details>
      {/if}
    {:else}
      <p class="text-[11px] text-neutral-500">
        {locale.t("generation.video.rife_off_hint", { fps: generation.videoFps })}
      </p>
    {/if}

    {#if rifeInstall.installed === false && !rifeInstall.installing && !generation.videoRifeEnabled}
      <p class="text-[11px] text-neutral-500">{locale.t("generation.video.rife_install_hint")}</p>
    {/if}

    {#if rifeInstall.installing}
      <div class="rounded-lg border border-amber-600/60 bg-amber-900/25 px-3 py-2 space-y-1.5">
        <div class="flex items-center gap-2 text-xs text-amber-200">
          <div
            class="w-3.5 h-3.5 border-2 border-amber-300 border-t-transparent rounded-full animate-spin shrink-0"
          ></div>
          <span>
            {#if rifeInstall.step === "restart"}
              {locale.t("generation.video.rife_install_restarting")}
            {:else if rifeInstall.step === "verify"}
              {locale.t("generation.video.rife_install_verifying")}
            {:else if rifeInstall.step === "download"}
              {locale.t("generation.video.rife_install_downloading")}
            {:else}
              {locale.t("generation.video.rife_install_starting")}
            {/if}
          </span>
        </div>
        {#if rifeInstall.message}
          <p class="text-[10px] font-mono text-amber-300/80 break-all">{rifeInstall.message}</p>
        {/if}
        <div class="h-1 rounded-full bg-amber-950/60 overflow-hidden">
          <div
            class="h-full bg-amber-400 transition-all duration-300"
            style="width: {rifeInstall.percent}%"
          ></div>
        </div>
      </div>
    {/if}

    {#if rifeInstall.error}
      <p class="text-[11px] text-red-400">
        {locale.t("generation.video.rife_install_failed", { error: rifeInstall.error })}
      </p>
    {/if}
  </div>

  <!-- Sparse attention (BlockSparseAttention: Spark, Sol, VSA / VSA2) -->
  <div class="space-y-2 pt-1 border-t border-neutral-800">
    <div>
      <label
        for="video-sparse-attention"
        class="flex items-center text-xs {sparseAttnAvailable === false ? 'text-neutral-600' : 'text-neutral-400'} pt-1 mb-1"
      >
        <span>
          {locale.t("generation.sampler.sparse_attention")}<InfoTip
            text={locale.t("generation.sampler.sparse_attention_tip")}
          />
        </span>
      </label>
      <select
        id="video-sparse-attention"
        value={generation.sparseAttention}
        disabled={sparseAttnAvailable === false}
        onchange={(e) => {
          generation.setSparseAttention(
            (e.currentTarget as HTMLSelectElement).value as "" | "spark-attn" | "sol-attn" | "vsa",
          );
        }}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-40 disabled:cursor-not-allowed"
      >
        <option value="">{locale.t("generation.sampler.sparse_attention_off")}</option>
        <option value="spark-attn">{locale.t("generation.sampler.sparse_attention_spark")}</option>
        <option value="sol-attn">{locale.t("generation.sampler.sparse_attention_sol")}</option>
        <option value="vsa">{locale.t("generation.sampler.sparse_attention_vsa")}</option>
      </select>
    </div>

    {#if sparseAttnAvailable === false}
      <p class="text-[10px] text-amber-400 -mt-1">
        {locale.t("generation.sampler.sparse_attention_unavailable")}
      </p>
    {/if}

    {#if generation.sparseAttention === "spark-attn" || generation.sparseAttention === "vsa"}
      <div use:scrollCapture>
        <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>
            {locale.t("generation.sampler.sparse_attention_keep_percent")}<InfoTip
              text={locale.t("generation.sampler.sparse_attention_keep_percent_tip")}
            />
          </span>
          <EditableValue
            value={generation.sparseAttentionKeepPercent}
            min={0.5}
            max={95}
            step={0.5}
            decimals={1}
            suffix="%"
            onchange={(v) => {
              generation.sparseAttentionKeepPercent = Math.max(0.5, Math.min(95, v));
              generation.saveSettings();
            }}
          />
        </label>
        <input
          type="range"
          bind:value={generation.sparseAttentionKeepPercent}
          onchange={() => generation.saveSettings()}
          min="0.5"
          max="95"
          step="0.5"
          class="w-full accent-indigo-500"
        />
      </div>
    {:else if generation.sparseAttention === "sol-attn"}
      <div use:scrollCapture>
        <label class="flex items-center justify-between text-xs text-neutral-400 mb-1">
          <span>
            {locale.t("generation.sampler.sparse_attention_tau")}<InfoTip
              text={locale.t("generation.sampler.sparse_attention_tau_tip")}
            />
          </span>
          <EditableValue
            value={generation.sparseAttentionTau}
            min={0}
            max={4}
            step={0.05}
            decimals={2}
            onchange={(v) => {
              generation.sparseAttentionTau = Math.max(0, Math.min(4, v));
              generation.saveSettings();
            }}
          />
        </label>
        <input
          type="range"
          bind:value={generation.sparseAttentionTau}
          onchange={() => generation.saveSettings()}
          min="0"
          max="4"
          step="0.05"
          class="w-full accent-indigo-500"
        />
      </div>
    {/if}

    {#if isH3 && generation.sparseAttention !== ""}
      <label class="flex items-center gap-2 text-xs text-neutral-400 cursor-pointer select-none">
        <input
          type="checkbox"
          bind:checked={generation.sparseAttentionRefOnly}
          onchange={() => generation.saveSettings()}
          class="w-4 h-4 accent-indigo-500 rounded"
        />
        <span>
          {locale.t("generation.video.sparse_attention_ref_only")}<InfoTip
            text={locale.t("generation.video.sparse_attention_ref_only_tip")}
          />
        </span>
      </label>
    {/if}
  </div>

  {#if supportsContextWindows}
    <!-- Native ComfyUI Context Windows -->
    <div class="space-y-2 pt-1 border-t border-neutral-800">
      <label class="flex items-center gap-2 text-xs text-neutral-300 pt-1 cursor-pointer select-none">
        <input
          type="checkbox"
          id="video-context-windows"
          checked={generation.videoContextWindows}
          onchange={(e) => {
            generation.videoContextWindows = (e.currentTarget as HTMLInputElement).checked;
            generation.saveSettings();
          }}
          class="h-4 w-4 accent-indigo-500 rounded"
        />
        <span>
          {locale.t("generation.video.context_windows")}
          <InfoTip text={locale.t("generation.video.context_windows_tip")} />
        </span>
      </label>

      {#if generation.videoContextWindows}
        <div class="grid grid-cols-2 gap-2">
          <div>
            <label
              for="video-context-length"
              class="flex items-center justify-between text-[11px] text-neutral-400 mb-1"
            >
              <span>
                {locale.t("generation.video.context_length")}
                <InfoTip text={locale.t("generation.video.context_length_tip")} />
              </span>
              <span class="tabular-nums">
                <EditableValue
                  value={ctxLength}
                  min={ctxMinLength}
                  max={ctxMaxLength}
                  step={ctxStepLength}
                  onchange={setContextLength}
                />
              </span>
            </label>
            <input
              id="video-context-length"
              type="range"
              min={ctxMinLength}
              max={ctxMaxLength}
              step={ctxStepLength}
              value={ctxLength}
              oninput={(e) => setContextLength(Number((e.currentTarget as HTMLInputElement).value))}
              class="w-full accent-indigo-500"
            />
          </div>
          <div>
            <label
              for="video-context-overlap"
              class="flex items-center justify-between text-[11px] text-neutral-400 mb-1"
            >
              <span>
                {locale.t("generation.video.context_overlap")}
                <InfoTip text={locale.t("generation.video.context_overlap_tip")} />
              </span>
              <span class="tabular-nums">
                <EditableValue
                  value={ctxOverlap}
                  min={ctxMinOverlap}
                  max={ctxMaxOverlap}
                  step={ctxStepOverlap}
                  onchange={setContextOverlap}
                />
              </span>
            </label>
            <input
              id="video-context-overlap"
              type="range"
              min={ctxMinOverlap}
              max={ctxMaxOverlap}
              step={ctxStepOverlap}
              value={ctxOverlap}
              oninput={(e) => setContextOverlap(Number((e.currentTarget as HTMLInputElement).value))}
              class="w-full accent-indigo-500"
            />
          </div>
        </div>
      {/if}
    </div>
  {/if}

  {#if isLtx}
    <!-- LTX-2.5 2-stage latent upscaling & sampling -->
    <div class="space-y-2 pt-1 border-t border-neutral-800">
      <label class="flex items-center gap-2 text-xs text-neutral-300 pt-1 cursor-pointer select-none">
        <input
          type="checkbox"
          checked={generation.videoTwoStageUpscale}
          onchange={(e) => {
            generation.videoTwoStageUpscale = (e.currentTarget as HTMLInputElement).checked;
            generation.saveSettings();
          }}
          class="h-4 w-4 accent-indigo-500 rounded"
        />
        <span>
          {locale.t("generation.video.ltx_two_stage")}
          <InfoTip text={locale.t("generation.video.ltx_two_stage_tip")} />
        </span>
      </label>

      {#if generation.videoTwoStageUpscale}
        <div>
          <label for="ltx-latent-upscaler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.ltx_upscaler_model")}
          </label>
          <select
            id="ltx-latent-upscaler"
            value={generation.videoLatentUpscaler ?? ""}
            onchange={(e) => {
              generation.videoLatentUpscaler = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t("common.none")}</option>
            {#each models.latentUpscaleModels as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>
      {/if}

      <div class="grid grid-cols-2 gap-2">
        <div>
          <label for="ltx-cfg" class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span>{locale.t("generation.sampler.cfg")}<InfoTip text={locale.t("generation.video.ltx_cfg_tip")} /></span>
            <EditableValue
              value={generation.cfg}
              min={1}
              max={15}
              step={0.1}
              decimals={1}
              onchange={(v) => {
                generation.cfg = v;
                generation.saveSettings();
              }}
            />
          </label>
          <input
            id="ltx-cfg"
            type="range"
            min="1"
            max="10"
            step="0.5"
            bind:value={generation.cfg}
            onchange={() => generation.saveSettings()}
            class="w-full accent-indigo-500"
          />
        </div>
        <div>
          <label for="ltx-sampler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_sampler")}
          </label>
          <select
            id="ltx-sampler"
            value={generation.videoSampler ?? "euler_ancestral"}
            onchange={(e) => {
              generation.videoSampler = (e.currentTarget as HTMLSelectElement).value || "euler_ancestral";
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each [...new Set(["euler_ancestral", "euler", "res_multistep", ...models.samplers])] as s (s)}
              <option value={s}>{s}</option>
            {/each}
          </select>
        </div>
      </div>

      <VideoLoraStack target="primary" />
    </div>

    <!-- LTX-2.5 Models -->
    <div class="space-y-2 pt-1 border-t border-neutral-800">
      <span class="block text-xs text-neutral-400 pt-2">
        {locale.t("generation.video.models")}
        <InfoTip text={locale.t("generation.video.ltx_models_tip")} />
      </span>

      <select
        id="ltx-model-stack"
        value={selectedLtxPreset}
        onchange={(e) => {
          selectedLtxPreset = (e.currentTarget as HTMLSelectElement).value as LtxPresetId;
          ltxPresetResolved = true;
          stackError = null;
          applyLtxStack();
          generation.saveSettings();
        }}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
      >
        {#each LTX_STACK_PRESETS as preset (preset.id)}
          <option value={preset.id}>{locale.t(preset.labelKey)}</option>
        {/each}
        <option value="custom">{locale.t(H3_CUSTOM_TIER_LABEL_KEY)}</option>
      </select>

      {#if ltxPresetSpec?.requiresHfAuth}
        <p class="text-[11px] text-amber-300">
          {hfTokenConfigured
            ? locale.t("generation.video.ltx_gated_license_hint")
            : locale.t("generation.video.ltx_gated_token_hint")}
          <a
            href={LTX_MODEL_PAGE_URL}
            target="_blank"
            rel="noopener noreferrer"
            class="underline text-indigo-300 hover:text-indigo-200 ml-1"
          >
            Lightricks/LTX-2.5
          </a>
        </p>
      {/if}

      {#if selectedLtxPreset === "custom"}
        <div class="space-y-2">
          <div>
            <label for="ltx-diffusion-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.custom_diffusion_model")}
            </label>
            <select
              id="ltx-diffusion-model"
              value={generation.videoDiffusionModel ?? ""}
              onchange={(e) => {
                generation.videoDiffusionModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each ltxDiffusionChoices as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
          <div>
            <label for="ltx-clip-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.custom_clip_model")}
            </label>
            <select
              id="ltx-clip-model"
              value={generation.videoClipModel ?? ""}
              onchange={(e) => {
                generation.videoClipModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each models.textEncoders as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
          <div>
            <label for="ltx-vae-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.custom_vae_model")}
            </label>
            <select
              id="ltx-vae-model"
              value={generation.videoVaeModel ?? ""}
              onchange={(e) => {
                generation.videoVaeModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each models.vaes as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
          <div>
            <label for="ltx-audio-vae-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.custom_audio_vae_model")}
            </label>
            <select
              id="ltx-audio-vae-model"
              value={generation.videoAudioVaeModel ?? ""}
              onchange={(e) => {
                generation.videoAudioVaeModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each models.vaes as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
        </div>
      {:else}
        <div class="space-y-1">
          {#each ltxFiles as entry (entry.file.filename)}
            {@const installed = installedName(entry.file) !== null}
            <div class="flex items-center gap-2 text-[11px]">
              <div class="min-w-0 flex-1">
                <p class="text-neutral-300 truncate">{locale.t(entry.roleKey)}</p>
                <p class="text-neutral-500 truncate" title={entry.file.filename}>{entry.file.filename}</p>
              </div>
              <span class="shrink-0 font-mono text-neutral-500">{locale.formatBytes(entry.file.sizeBytes)}</span>
              {#if installed}
                <svg class="w-3.5 h-3.5 shrink-0 text-emerald-400" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-label={locale.t("generation.video.stack_file_installed")} role="img">
                  <path stroke-linecap="round" stroke-linejoin="round" stroke-width="3" d="M5 13l4 4L19 7" />
                </svg>
              {:else}
                <button
                  type="button"
                  onclick={() => downloadOne(entry.file)}
                  disabled={downloadingStack || downloadingFile !== null}
                  class="shrink-0 px-2 py-1 rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 disabled:opacity-50 transition-colors"
                >
                  {locale.t("generation.video.stack_download_one")}
                </button>
              {/if}
            </div>
          {/each}
        </div>

        {#if missingLtxFiles.length === 0}
          <p class="text-[11px] text-neutral-500">{locale.t("generation.video.stack_ready")}</p>
        {:else}
          <p class="text-[11px] text-amber-300">
            {locale.t("generation.video.stack_missing", {
              count: missingLtxFiles.length,
              total: ltxFiles.length,
              size: locale.formatBytes(ltxDownloadBytes),
            })}
          </p>
          <button
            type="button"
            onclick={downloadLtxStack}
            disabled={downloadingStack || downloadingFile !== null}
            class="w-full px-3 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-sm text-white transition-colors"
          >
            {downloadingStack
              ? locale.t("generation.video.stack_downloading")
              : locale.t("generation.video.stack_download", {
                  count: missingLtxFiles.length,
                  size: locale.formatBytes(ltxDownloadBytes),
                })}
          </button>
        {/if}

        {#if (downloadingStack || downloadingFile !== null) && dlOrder.length > 0}
          {@render downloadRows()}
        {/if}
        {#if stackError}
          <p class="text-[11px] text-red-400">{locale.t("generation.video.stack_download_failed", { error: stackError })}</p>
        {/if}
      {/if}
    </div>
  {:else if isWan}
    <!-- Wan 2.2 sampling & LoRA stacks -->
    <div class="space-y-2 pt-1 border-t border-neutral-800">
      <div class="grid grid-cols-2 gap-2 pt-1">
        <div>
          <label for="wan-steps" class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span>{locale.t("generation.sampler.steps")}</span>
            <EditableValue
              value={generation.steps}
              min={2}
              max={60}
              step={1}
              onchange={(v) => {
                generation.steps = Math.round(v);
                generation.saveSettings();
              }}
            />
          </label>
          <input
            id="wan-steps"
            type="range"
            min="2"
            max="50"
            step="1"
            bind:value={generation.steps}
            onchange={() => generation.saveSettings()}
            class="w-full accent-indigo-500"
          />
        </div>
        <div>
          <label for="wan-cfg" class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span>{locale.t("generation.sampler.cfg")}</span>
            <EditableValue
              value={generation.cfg}
              min={1}
              max={15}
              step={0.1}
              decimals={1}
              onchange={(v) => {
                generation.cfg = v;
                generation.saveSettings();
              }}
            />
          </label>
          <input
            id="wan-cfg"
            type="range"
            min="1"
            max="10"
            step="0.5"
            bind:value={generation.cfg}
            onchange={() => generation.saveSettings()}
            class="w-full accent-indigo-500"
          />
        </div>
      </div>

      <div class="grid grid-cols-2 gap-2">
        <div>
          <label for="wan-sampler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_sampler")}
          </label>
          <select
            id="wan-sampler"
            value={generation.videoSampler ?? "euler"}
            onchange={(e) => {
              generation.videoSampler = (e.currentTarget as HTMLSelectElement).value || "euler";
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each [...new Set(["euler", "uni_pc", "dpmpp_2m", ...models.samplers])] as s (s)}
              <option value={s}>{s}</option>
            {/each}
          </select>
        </div>
        <div>
          <label for="wan-scheduler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_scheduler")}
          </label>
          <select
            id="wan-scheduler"
            value={generation.videoScheduler ?? "simple"}
            onchange={(e) => {
              generation.videoScheduler = (e.currentTarget as HTMLSelectElement).value || "simple";
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each [...new Set(["simple", "normal", "beta", ...models.schedulers])] as s (s)}
              <option value={s}>{s}</option>
            {/each}
          </select>
        </div>
      </div>

      <VideoLoraStack target="primary" />
      {#if wanIsDual}
        <VideoLoraStack target="low_noise" />
      {/if}
    </div>

    <!-- Wan 2.2 Models -->
    <div class="space-y-2 pt-1 border-t border-neutral-800">
      <span class="block text-xs text-neutral-400 pt-2">
        {locale.t("generation.video.models")}
        <InfoTip text={locale.t("generation.video.wan_models_tip")} />
      </span>

      <div class="space-y-2">
        <div>
          <label for="wan-diffusion-model" class="block text-[11px] text-neutral-400 mb-1">
            {wanIsDual ? locale.t("generation.video.wan_role_high_noise") : locale.t("generation.video.custom_diffusion_model")}
          </label>
          <select
            id="wan-diffusion-model"
            value={generation.videoDiffusionModel ?? ""}
            onchange={(e) => {
              const next = (e.currentTarget as HTMLSelectElement).value || null;
              generation.videoDiffusionModel = next;
              if (wanIsDual && next) {
                const partner = findWanVideoLowNoisePartner(next, models.diffusionModels);
                if (partner) generation.videoLowNoiseModel = partner;
              }
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t("common.none")}</option>
            {#each wanHighChoices as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>

        {#if wanIsDual}
          <div>
            <label for="wan-low-noise-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.wan_role_low_noise")}
            </label>
            <select
              id="wan-low-noise-model"
              value={generation.videoLowNoiseModel ?? ""}
              onchange={(e) => {
                generation.videoLowNoiseModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each wanLowChoices as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
        {/if}

        <div>
          <label for="wan-clip-model" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_clip_model")}
          </label>
          <select
            id="wan-clip-model"
            value={generation.videoClipModel ?? ""}
            onchange={(e) => {
              generation.videoClipModel = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t("common.none")}</option>
            {#each models.textEncoders as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>

        <div>
          <label for="wan-vae-model" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_vae_model")}
          </label>
          <select
            id="wan-vae-model"
            value={generation.videoVaeModel ?? ""}
            onchange={(e) => {
              generation.videoVaeModel = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t("common.none")}</option>
            {#each models.vaes as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>

        {#if isWanS2v}
          <div>
            <label for="wan-audio-encoder" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.wan_s2v_audio_encoder")}
            </label>
            <select
              id="wan-audio-encoder"
              value={generation.videoAudioEncoder ?? ""}
              onchange={(e) => {
                generation.videoAudioEncoder = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each models.audioEncoders as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
        {/if}
      </div>

      <div class="space-y-1 pt-1">
        {#each wanEntries as entry (entry.file.filename)}
          {@const installed = installedName(entry.file) !== null}
          <div class="flex items-center gap-2 text-[11px]">
            <div class="min-w-0 flex-1">
              <p class="text-neutral-300 truncate">{locale.t(entry.roleKey)}</p>
              <p class="text-neutral-500 truncate" title={entry.file.filename}>{entry.file.filename}</p>
            </div>
            <span class="shrink-0 font-mono text-neutral-500">{locale.formatBytes(entry.file.sizeBytes)}</span>
            {#if installed}
              <svg class="w-3.5 h-3.5 shrink-0 text-emerald-400" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-label={locale.t("generation.video.stack_file_installed")} role="img">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="3" d="M5 13l4 4L19 7" />
              </svg>
            {:else}
              <button
                type="button"
                onclick={() => downloadOne(entry.file)}
                disabled={downloadingStack || downloadingFile !== null}
                class="shrink-0 px-2 py-1 rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 disabled:opacity-50 transition-colors"
              >
                {locale.t("generation.video.stack_download_one")}
              </button>
            {/if}
          </div>
        {/each}
      </div>

      {#if missingWanFiles.length === 0}
        <p class="text-[11px] text-neutral-500">{locale.t("generation.video.stack_ready")}</p>
      {:else}
        <p class="text-[11px] text-amber-300">
          {locale.t("generation.video.stack_missing", {
            count: missingWanFiles.length,
            total: wanEntries.length,
            size: locale.formatBytes(wanDownloadBytes),
          })}
        </p>
        <button
          type="button"
          onclick={downloadWanStack}
          disabled={downloadingStack || downloadingFile !== null}
          class="w-full px-3 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-sm text-white transition-colors"
        >
          {downloadingStack
            ? locale.t("generation.video.stack_downloading")
            : locale.t("generation.video.stack_download", {
                count: missingWanFiles.length,
                size: locale.formatBytes(wanDownloadBytes),
              })}
        </button>
      {/if}

      {#if wanTurboLoraFiles.length > 0 && missingWanTurboLoras.length > 0}
        <button
          type="button"
          onclick={downloadWanTurboLoras}
          disabled={downloadingStack || downloadingFile !== null}
          class="w-full px-3 py-1.5 rounded-lg border border-neutral-700 bg-neutral-800 hover:border-indigo-500 text-xs text-neutral-200 disabled:opacity-50 transition-colors"
        >
          {locale.t("generation.video.wan_download_lightx2v", {
            size: locale.formatBytes(missingWanTurboLoras.reduce((sum, f) => sum + f.sizeBytes, 0)),
          })}
        </button>
      {/if}

      {#if (downloadingStack || downloadingFile !== null) && dlOrder.length > 0}
        {@render downloadRows()}
      {/if}
      {#if stackError}
        <p class="text-[11px] text-red-400">{locale.t("generation.video.stack_download_failed", { error: stackError })}</p>
      {/if}
    </div>
  {:else if isPan2}
    <!-- PAN 2 / Fast PAN 2 sampling & LoRA stack -->
    <div class="space-y-2 pt-1 border-t border-neutral-800">
      <div class="grid grid-cols-2 gap-2 pt-1">
        <div>
          <label for="pan2-steps" class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span>{locale.t("generation.sampler.steps")}<InfoTip text={locale.t("generation.video.pan2_steps_tip")} /></span>
            <EditableValue
              value={generation.steps}
              min={1}
              max={100}
              step={1}
              onchange={(v) => {
                generation.steps = Math.round(v);
                generation.saveSettings();
              }}
            />
          </label>
          <input
            id="pan2-steps"
            type="range"
            min="1"
            max="60"
            step="1"
            bind:value={generation.steps}
            onchange={() => generation.saveSettings()}
            class="w-full accent-indigo-500"
          />
        </div>
        <div>
          <label for="pan2-cfg" class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
            <span>{locale.t("generation.sampler.cfg")}<InfoTip text={locale.t("generation.video.pan2_cfg_tip")} /></span>
            <EditableValue
              value={generation.cfg}
              min={1}
              max={15}
              step={0.1}
              decimals={1}
              onchange={(v) => {
                generation.cfg = v;
                generation.saveSettings();
              }}
            />
          </label>
          <input
            id="pan2-cfg"
            type="range"
            min="1"
            max="10"
            step="0.1"
            bind:value={generation.cfg}
            onchange={() => generation.saveSettings()}
            class="w-full accent-indigo-500"
          />
        </div>
      </div>

      <div class="grid grid-cols-2 gap-2">
        <div>
          <label for="pan2-sampler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_sampler")}
          </label>
          <select
            id="pan2-sampler"
            value={generation.videoSampler ?? "euler"}
            onchange={(e) => {
              generation.videoSampler = (e.currentTarget as HTMLSelectElement).value || "euler";
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each [...new Set(["euler", ...models.samplers])] as s (s)}
              <option value={s}>{s}</option>
            {/each}
          </select>
        </div>
        <div>
          <label for="pan2-scheduler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_scheduler")}
          </label>
          <select
            id="pan2-scheduler"
            value={generation.videoScheduler ?? "simple"}
            onchange={(e) => {
              generation.videoScheduler = (e.currentTarget as HTMLSelectElement).value || "simple";
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each [...new Set(["simple", "normal", "beta", ...models.schedulers])] as s (s)}
              <option value={s}>{s}</option>
            {/each}
          </select>
        </div>
      </div>

      <VideoLoraStack target="primary" />
    </div>

    <!-- PAN 2 Models -->
    <div class="space-y-2 pt-1 border-t border-neutral-800">
      <span class="block text-xs text-neutral-400 pt-2">
        {locale.t("generation.video.models")}
        <InfoTip text={locale.t("generation.video.pan2_models_tip")} />
      </span>

      <select
        id="pan2-model-stack"
        value={selectedPan2Preset}
        onchange={(e) => {
          selectedPan2Preset = (e.currentTarget as HTMLSelectElement).value as Pan2PresetId;
          pan2PresetResolved = true;
          stackError = null;
          applyPan2SamplingDefaults(selectedPan2Preset);
          applyPan2Stack();
          generation.saveSettings();
        }}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
      >
        {#each PAN2_STACK_PRESETS as preset (preset.id)}
          <option value={preset.id}>{locale.t(preset.labelKey)}</option>
        {/each}
        <option value="custom">{locale.t(H3_CUSTOM_TIER_LABEL_KEY)}</option>
      </select>

      {#if selectedPan2Preset === "custom"}
        <div class="space-y-2">
          <div>
            <label for="pan2-diffusion-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.custom_diffusion_model")}
            </label>
            <select
              id="pan2-diffusion-model"
              value={generation.videoDiffusionModel ?? ""}
              onchange={(e) => {
                generation.videoDiffusionModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each pan2DiffusionChoices as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
          <div>
            <label for="pan2-clip-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.custom_clip_model")}
            </label>
            <select
              id="pan2-clip-model"
              value={generation.videoClipModel ?? ""}
              onchange={(e) => {
                generation.videoClipModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each models.textEncoders as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
          <div>
            <label for="pan2-vae-model" class="block text-[11px] text-neutral-400 mb-1">
              {locale.t("generation.video.custom_vae_model")}
            </label>
            <select
              id="pan2-vae-model"
              value={generation.videoVaeModel ?? ""}
              onchange={(e) => {
                generation.videoVaeModel = (e.currentTarget as HTMLSelectElement).value || null;
                generation.saveSettings();
              }}
              class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
            >
              <option value="">{locale.t("common.none")}</option>
              {#each models.vaes as m (m)}
                <option value={m}>{m}</option>
              {/each}
            </select>
          </div>
        </div>
      {:else}
        <div class="space-y-1">
          {#each pan2Files as entry (entry.file.filename)}
            {@const installed = installedName(entry.file) !== null}
            <div class="flex items-center gap-2 text-[11px]">
              <div class="min-w-0 flex-1">
                <p class="text-neutral-300 truncate">{locale.t(entry.roleKey)}</p>
                <p class="text-neutral-500 truncate" title={entry.file.filename}>{entry.file.filename}</p>
              </div>
              <span class="shrink-0 font-mono text-neutral-500">{locale.formatBytes(entry.file.sizeBytes)}</span>
              {#if installed}
                <svg class="w-3.5 h-3.5 shrink-0 text-emerald-400" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-label={locale.t("generation.video.stack_file_installed")} role="img">
                  <path stroke-linecap="round" stroke-linejoin="round" stroke-width="3" d="M5 13l4 4L19 7" />
                </svg>
              {:else}
                <button
                  type="button"
                  onclick={() => downloadOne(entry.file)}
                  disabled={downloadingStack || downloadingFile !== null}
                  class="shrink-0 px-2 py-1 rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 disabled:opacity-50 transition-colors"
                >
                  {locale.t("generation.video.stack_download_one")}
                </button>
              {/if}
            </div>
          {/each}
        </div>

        {#if missingPan2Files.length === 0}
          <p class="text-[11px] text-neutral-500">{locale.t("generation.video.stack_ready")}</p>
        {:else}
          <p class="text-[11px] text-amber-300">
            {locale.t("generation.video.stack_missing", {
              count: missingPan2Files.length,
              total: pan2Files.length,
              size: locale.formatBytes(pan2DownloadBytes),
            })}
          </p>
          <button
            type="button"
            onclick={downloadPan2Stack}
            disabled={downloadingStack || downloadingFile !== null}
            class="w-full px-3 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 text-sm text-white transition-colors"
          >
            {downloadingStack
              ? locale.t("generation.video.stack_downloading")
              : locale.t("generation.video.stack_download", {
                  count: missingPan2Files.length,
                  size: locale.formatBytes(pan2DownloadBytes),
                })}
          </button>
        {/if}

        {#if (downloadingStack || downloadingFile !== null) && dlOrder.length > 0}
          {@render downloadRows()}
        {/if}
        {#if stackError}
          <p class="text-[11px] text-red-400">{locale.t("generation.video.stack_download_failed", { error: stackError })}</p>
        {/if}
      {/if}
    </div>
  {:else}
  <!-- The user's own H3 LoRAs, chained before the acceleration adapter. -->
  <VideoLoraStack />

  <!-- One exclusive sampling mode. Existing Turbo preferences are preserved. -->
  <div class="space-y-2">
    <label class="flex min-h-11 items-center gap-2 text-xs text-neutral-300">
      <input type="checkbox" bind:checked={generation.videoSaveDraft} onchange={() => generation.saveSettings()} />
      {locale.t("generation.video.save_draft")}
    </label>
    <p class="text-[11px] text-neutral-500">{locale.t("generation.video.save_draft_hint")}</p>
    {#if generation.videoSaveDraft && !generation.videoDraftFits}
      <p class="text-[11px] text-amber-300">{locale.t("generation.video.draft_too_large")}</p>
    {/if}
    {#if generation.videoSaveDraft && !generation.videoDraftNodesReady}
      <p class="text-[11px] text-amber-300">{locale.t("generation.video.draft_nodes")}</p>
    {/if}
  </div>
  <div class="space-y-2">
    <label for="video-acceleration" class="block text-xs text-neutral-400">
      {locale.t("generation.video.acceleration")}
    </label>
    <select id="video-acceleration" value={generation.videoAcceleration}
      disabled={accelerationBusy} onchange={selectAcceleration}
      class="w-full min-h-11 rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-2 text-xs text-neutral-100 disabled:opacity-50">
      <option value="standard">{locale.t("generation.video.acceleration_standard")}</option>
      <option value="turbo">{locale.t("generation.video.acceleration_turbo")}</option>
    </select>

    {#if generation.videoTurboEnabled}
      <label for="video-turbo-preset" class="block text-xs text-neutral-400">{locale.t("generation.video.turbo_preset")}</label>
      <select id="video-turbo-preset" value={turboPreset.id} disabled={accelerationBusy}
        onchange={(e) => { generation.videoTurboPreset = e.currentTarget.value as typeof generation.videoTurboPreset; generation.saveSettings(); }}
        class="w-full min-h-11 rounded-lg border border-neutral-700 bg-neutral-900 px-3 text-xs text-neutral-200">
        {#each H3_TURBO_PRESETS.filter(p => !p.variant || p.variant === generation.videoVariant) as preset (preset.id)}
          <option value={preset.id}>{preset.label}</option>
        {/each}
      </select>
      {#if loraPresetSelected}<p class="text-[11px] text-neutral-400">{locale.t("generation.video.lightx_hint", { steps: turboPreset.steps ?? 8, video: turboPreset.videoShift })}</p>{/if}
      {#if tinyTurboMismatch}
        <p class="text-[11px] text-amber-300">{locale.t("generation.video.tiny_turbo_warning")}</p>
      {/if}
    {/if}
    <p class="text-[11px] text-neutral-500">
      {generation.videoTurboEnabled
        ? locale.t("generation.video.turbo_on_hint", { steps: turboPreset.steps ?? generation.videoTurboSteps, standard: H3_DEFAULT_STEPS })
        : locale.t("generation.video.turbo_off_hint", { steps: H3_DEFAULT_STEPS })}
    </p>

    {#if generation.videoTurboEnabled && !loraPresetSelected}
      <div use:scrollCapture>
        <label
          class="flex items-center justify-between text-[11px] text-neutral-500 mb-1"
          for="video-turbo-steps"
        >
          <span>
            {locale.t("generation.video.turbo_steps")}
            <InfoTip text={locale.t("generation.video.turbo_steps_tip")} />
          </span>
          <EditableValue
            value={generation.videoTurboSteps}
            min={H3_TURBO_MIN_STEPS}
            max={H3_TURBO_MAX_STEPS}
            step={1}
            onchange={setTurboSteps}
          />
        </label>
        <input
          type="range"
          id="video-turbo-steps"
          min={H3_TURBO_MIN_STEPS}
          max={H3_TURBO_MAX_STEPS}
          step="1"
          value={generation.videoTurboSteps}
          oninput={(e) => setTurboSteps(Number((e.currentTarget as HTMLInputElement).value))}
          class="w-full accent-indigo-500"
        />
      </div>
    {/if}

    {#if generation.videoTurboEnabled && !turboReady && !turboInstalling}
      <p class="text-[11px] text-neutral-500">
        {locale.t("generation.video.turbo_install_hint", {
          size: locale.formatBytes(turboPreset.file.sizeBytes),
        })}
      </p>
      <button type="button" onclick={() => void installTurbo()} disabled={accelerationBusy || progress.isGenerating || !canInstallLocally}
        class="min-h-11 rounded-lg border border-neutral-700 bg-neutral-800 px-3 py-2 text-xs text-neutral-200 hover:bg-neutral-700 disabled:opacity-50">
        {locale.t("generation.video.turbo_install_button")}
      </button>
      {#if !canInstallLocally}
        <p class="text-[11px] text-neutral-400">{locale.t("generation.model.external_download_hint")}</p>
      {/if}
      <button type="button" onclick={() => { void loadTurboState(); void models.refresh(); }} disabled={accelerationBusy}
        class="min-h-11 px-3 text-xs text-neutral-300 underline disabled:opacity-50">{locale.t("generation.video.acceleration_refresh")}</button>
    {/if}

    {#if turboInstalling}
      <div class="rounded-lg border border-amber-600/60 bg-amber-900/25 px-3 py-2 space-y-1.5">
        <div class="flex items-center gap-2 text-xs text-amber-200">
          <div
            class="w-3.5 h-3.5 border-2 border-amber-300 border-t-transparent rounded-full animate-spin shrink-0"
          ></div>
          <span>
            {#if turboInstallStep === "restart"}
              {locale.t("generation.video.turbo_install_restarting")}
            {:else if turboInstallStep === "verify"}
              {locale.t("generation.video.turbo_install_verifying")}
            {:else if turboInstallStep === "lora"}
              {locale.t("generation.video.turbo_install_downloading")}
            {:else}
              {locale.t("generation.video.turbo_install_starting")}
            {/if}
          </span>
        </div>
        {#if turboInstallMessage}
          <p class="text-[10px] font-mono text-amber-300/80 break-all">{turboInstallMessage}</p>
        {/if}
        <div class="h-1 rounded-full bg-amber-950/60 overflow-hidden">
          <div
            class="h-full bg-amber-400 transition-all duration-300"
            style="width: {turboInstallPercent}%"
          ></div>
        </div>
      </div>

      {#if dlOrder.length > 0}
        {@render downloadRows()}
      {/if}
    {/if}

    {#if turboInstallError}
      <p class="text-[11px] text-red-400">
        {locale.t("generation.video.turbo_install_failed", { error: turboInstallError })}
      </p>
    {/if}
  </div>

  <!-- TeaCache -->
  <div class="space-y-2">
    <div class="flex items-center gap-2">
      <input
        type="checkbox"
        id="video-teacache-enabled"
        checked={generation.videoTeacacheEnabled}
        disabled={accelerationBusy}
        class="w-4 h-4 accent-indigo-500 rounded disabled:opacity-50"
        onchange={toggleTeacache}
      />
      <label for="video-teacache-enabled" class="text-xs text-neutral-400">
        {locale.t("generation.video.teacache")}<InfoTip
          text={locale.t("generation.video.teacache_tip")}
        />
      </label>
    </div>

    {#if generation.videoTeacacheEnabled && generation.videoTurboEnabled && isPddPreset(turboPreset.id)}
      <p class="text-[11px] text-amber-300">
        {locale.t("generation.video.teacache_pdd_skipped")}
      </p>
    {/if}

    {#if !teacacheReady && !teacacheInstalling && !generation.videoTeacacheEnabled}
      <p class="text-[11px] text-neutral-500">
        {locale.t("generation.video.teacache_install_hint")}
      </p>
    {/if}

    {#if teacacheInstalling}
      <div class="rounded-lg border border-amber-600/60 bg-amber-900/25 px-3 py-2 space-y-1.5">
        <div class="flex items-center gap-2 text-xs text-amber-200">
          <div
            class="w-3.5 h-3.5 border-2 border-amber-300 border-t-transparent rounded-full animate-spin shrink-0"
          ></div>
          <span>
            {#if teacacheInstallStep === "restart"}
              {locale.t("generation.video.turbo_install_restarting")}
            {:else if teacacheInstallStep === "verify"}
              {locale.t("generation.video.teacache_install_verifying")}
            {:else}
              {locale.t("generation.video.teacache_install_starting")}
            {/if}
          </span>
        </div>
        {#if teacacheInstallMessage}
          <p class="text-[10px] font-mono text-amber-300/80 break-all">{teacacheInstallMessage}</p>
        {/if}
        <div class="h-1 rounded-full bg-amber-950/60 overflow-hidden">
          <div
            class="h-full bg-amber-400 transition-all duration-300"
            style="width: {teacacheInstallPercent}%"
          ></div>
        </div>
      </div>
    {/if}

    {#if teacacheInstallError}
      <p class="text-[11px] text-red-400">
        {locale.t("generation.video.teacache_install_failed", { error: teacacheInstallError })}
      </p>
    {/if}
  </div>

  <!-- EasyCache (ComfyUI v0.50.0) -->
  <div class="space-y-2">
    <div class="flex items-center gap-2">
      <input
        type="checkbox"
        id="video-easycache-enabled"
        bind:checked={generation.easycacheEnabled}
        onchange={() => {
          if (generation.easycacheEnabled) generation.videoTeacacheEnabled = false;
          generation.saveSettings();
        }}
        disabled={generation.videoTeacacheEnabled}
        class="w-4 h-4 accent-indigo-500 rounded disabled:opacity-40 disabled:cursor-not-allowed"
      />
      <label
        for="video-easycache-enabled"
        class="flex items-center text-xs {generation.videoTeacacheEnabled ? 'text-neutral-600' : 'text-neutral-400'}"
      >
        {locale.t("generation.sampler.easycache_label")}<InfoTip
          text={locale.t("generation.sampler.easycache_tip")}
        />
      </label>
    </div>

    <div class="flex items-center gap-2">
      <input
        type="checkbox"
        id="video-torch-compile-enabled"
        bind:checked={generation.torchCompileEnabled}
        onchange={() => generation.saveSettings()}
        class="w-4 h-4 accent-indigo-500 rounded"
      />
      <label for="video-torch-compile-enabled" class="flex items-center text-xs text-neutral-400">
        {locale.t("generation.sampler.torch_compile_label")}<InfoTip
          text={locale.t("generation.sampler.torch_compile_tip")}
        />
      </label>
    </div>
    {#if generation.torchCompileEnabled}
      <select
        aria-label={locale.t("generation.sampler.torch_compile_backend")}
        bind:value={generation.torchCompileBackend}
        onchange={() => generation.saveSettings()}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
      >
        <option value="inductor">{locale.t("generation.sampler.torch_compile_inductor")}</option>
        <option value="cudagraphs">{locale.t("generation.sampler.torch_compile_cudagraphs")}</option>
      </select>
    {/if}
  </div>

  <!-- Live preview -->
  <div class="space-y-2">
    <div class="flex items-center gap-2">
      <input
        type="checkbox"
        id="video-live-preview"
        checked={generation.videoLivePreview}
        disabled={previewInstalling || (!previewTaeInstalled && !canInstallLocally)}
        class="w-4 h-4 accent-indigo-500 rounded disabled:opacity-50"
        onchange={toggleLivePreview}
      />
      <label for="video-live-preview" class="text-xs text-neutral-400">
        {locale.t("generation.video.live_preview")}<InfoTip
          text={locale.t("generation.video.live_preview_tip")}
        />
      </label>
    </div>

    {#if previewInstalling}
      {#if dlOrder.length > 0}
        {@render downloadRows()}
      {/if}
    {:else if previewTaeInstalled === false && !generation.videoLivePreview}
      <p class="text-[11px] text-neutral-500">
        {canInstallLocally
          ? locale.t("generation.video.live_preview_install_hint")
          : locale.t("generation.video.live_preview_remote_hint", { file: H3_PREVIEW_TAE.filename })}
      </p>
    {:else if previewTaeInstalled === false && generation.videoLivePreview}
      <p class="text-[11px] text-amber-300">
        {locale.t("generation.video.live_preview_remote_hint", { file: H3_PREVIEW_TAE.filename })}
      </p>
    {/if}

    {#if previewError}
      <p class="text-[11px] text-red-400">
        {locale.t("generation.video.live_preview_failed", { error: previewError })}
      </p>
    {/if}
  </div>

  <!-- Models -->
  <div class="space-y-2 pt-1 border-t border-neutral-800">
    <span class="block text-xs text-neutral-400 pt-2">
      {locale.t("generation.video.models")}
      <InfoTip text={locale.t("generation.video.models_tip")} />
    </span>

    <select
      id="video-model-stack"
      value={selectedTier}
      onchange={selectTier}
      class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
    >
      {#each H3_TIERS as tier (tier.id)}
        <option value={tier.id}>{locale.t(tier.labelKey)}</option>
      {/each}
      <option value="custom">{locale.t(H3_CUSTOM_TIER_LABEL_KEY)}</option>
    </select>

    {#if tierUnderpowered}
      <p class="text-[11px] text-amber-300">
        {locale.t("generation.video.stack_requires_blackwell")}
      </p>
    {/if}

    {#if tinyTurboMismatch}
      <p class="text-[11px] text-amber-300">
        {locale.t("generation.video.tiny_turbo_warning")}
      </p>
    {/if}

    {#if selectedTier === "custom"}
      <!-- Custom tier: the user picks all four model files from the model store. -->
      <div class="space-y-2">
        <p class="text-[11px] text-neutral-400">
          {locale.t("generation.video.custom_tip")}
        </p>

        <!-- Diffusion model -->
        <div>
          <label for="custom-diffusion-model" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_diffusion_model")}
          </label>
          <select
            id="custom-diffusion-model"
            value={generation.videoDiffusionModel ?? ""}
            onchange={(e) => {
              generation.videoDiffusionModel = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t('common.none')}</option>
            {#each models.diffusionModels as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>

        <!-- Text encoder -->
        <div>
          <label for="custom-clip-model" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_clip_model")}
          </label>
          <select
            id="custom-clip-model"
            value={generation.videoClipModel ?? ""}
            onchange={(e) => {
              generation.videoClipModel = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t('common.none')}</option>
            {#each models.textEncoders as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>

        <!-- Video VAE -->
        <div>
          <label for="custom-vae-model" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_vae_model")}
          </label>
          <select
            id="custom-vae-model"
            value={generation.videoVaeModel ?? ""}
            onchange={(e) => {
              generation.videoVaeModel = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t('common.none')}</option>
            {#each models.vaes as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>

        <!-- Audio VAE -->
        <div>
          <label for="custom-audio-vae-model" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_audio_vae_model")}
          </label>
          <select
            id="custom-audio-vae-model"
            value={generation.videoAudioVaeModel ?? ""}
            onchange={(e) => {
              generation.videoAudioVaeModel = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            <option value="">{locale.t('common.none')}</option>
            {#each models.vaes as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
        </div>

        <!-- Turbo LoRA -->
        <div>
          <label for="custom-turbo-lora" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_turbo_lora")}
          </label>
          <select
            id="custom-turbo-lora"
            disabled={turboLoraLocked}
            aria-describedby={turboLoraLocked ? "custom-turbo-lora-locked" : undefined}
            value={turboLoraLocked ? turboLoraName ?? turboPreset.file.filename : generation.videoTurboLora}
            onchange={(e) => {
              generation.videoTurboLora = (e.currentTarget as HTMLSelectElement).value;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
          >
            {#each models.loras as m (m)}
              <option value={m}>{m}</option>
            {/each}
          </select>
          {#if turboLoraLocked}
            <p id="custom-turbo-lora-locked" class="mt-1 text-[11px] text-neutral-400">
              {locale.t("generation.video.custom_turbo_lora_locked", { preset: turboPreset.label, larryvrh: H3_TURBO_PRESETS[0].label })}
            </p>
          {/if}
        </div>

        <!-- Sampler -->
        <div>
          <label for="custom-sampler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_sampler")}
          </label>
          <select
            id="custom-sampler"
            value={generation.videoTurboEnabled ? (loraPresetSelected ? "euler" : "__turbo__") : generation.videoSampler ?? ""}
            disabled={fixedSampling}
            aria-describedby={generation.videoTurboEnabled ? "custom-turbo-sampling-hint" : undefined}
            onchange={(e) => {
              generation.videoSampler = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
          >
            {#if generation.videoTurboEnabled && !loraPresetSelected}
              <option value="__turbo__">{locale.t("generation.video.custom_sampler_turbo")}</option>
            {:else}
              <option value="">{locale.t("generation.video.custom_sampler_default")}</option>
              {#each [...new Set([...models.samplers, "euler", "res_multistep"])] as s (s)}
                <option value={s}>{s}</option>
              {/each}
            {/if}
          </select>
        </div>

        <!-- Scheduler -->
        <div>
          <label for="custom-scheduler" class="block text-[11px] text-neutral-400 mb-1">
            {locale.t("generation.video.custom_scheduler")}
          </label>
          <select
            id="custom-scheduler"
            value={generation.videoTurboEnabled ? "simple" : generation.videoScheduler ?? ""}
            disabled={fixedSampling}
            aria-describedby={generation.videoTurboEnabled ? "custom-turbo-sampling-hint" : undefined}
            onchange={(e) => {
              generation.videoScheduler = (e.currentTarget as HTMLSelectElement).value || null;
              generation.saveSettings();
            }}
            class="w-full bg-neutral-800 border border-neutral-700 rounded px-2 py-1.5 text-xs text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors disabled:opacity-60 disabled:cursor-not-allowed"
          >
            {#if generation.videoTurboEnabled && !loraPresetSelected}
              <option value="simple">simple</option>
            {:else}
              <option value="">{locale.t("generation.video.custom_scheduler_default")}</option>
              {#each [...new Set([...models.schedulers, "simple", "beta", "normal"])] as s (s)}
                <option value={s}>{s}</option>
              {/each}
            {/if}
          </select>
        </div>
        {#if generation.videoTurboEnabled}
          <p id="custom-turbo-sampling-hint" class="text-[11px] text-neutral-400">
            {loraPresetSelected ? locale.t("generation.video.lightx_hint", { steps: turboPreset.steps ?? 8, video: turboPreset.videoShift }) : locale.t("generation.video.custom_turbo_sampling_hint")}
          </p>
        {/if}
      </div>
    {:else}
      <div class="space-y-1">
        {#each tierFiles as entry (entry.file.filename)}
          {@const installed = installedName(entry.file) !== null}
          <div class="flex items-center gap-2 text-[11px]">
            <div class="min-w-0 flex-1">
              <p class="text-neutral-300 truncate">
                {locale.t(entry.labelKey)}
                {#if entry.role === generation.videoVariant}
                  <span class="text-indigo-400">({locale.t("generation.video.role_in_use")})</span>
                {/if}
              </p>
              <p class="text-neutral-500 truncate" title={entry.file.filename}>
                {entry.file.filename}
              </p>
            </div>
            <span class="shrink-0 font-mono text-neutral-500">
              {locale.formatBytes(entry.file.sizeBytes)}
            </span>
            {#if installed}
              <svg
                class="w-3.5 h-3.5 shrink-0 text-emerald-400"
                fill="none"
                stroke="currentColor"
                viewBox="0 0 24 24"
                aria-label={locale.t("generation.video.stack_file_installed")}
                role="img"
              >
                <path
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  stroke-width="3"
                  d="M5 13l4 4L19 7"
                />
              </svg>
            {:else}
              <button
                type="button"
                onclick={() => downloadOne(entry.file)}
                disabled={downloadingStack || downloadingFile !== null || turboInstalling}
                class="shrink-0 px-2 py-1 rounded border border-neutral-700 text-neutral-300 hover:border-indigo-500 hover:text-indigo-300 disabled:opacity-50 disabled:hover:border-neutral-700 disabled:hover:text-neutral-300 transition-colors"
              >
                {locale.t("generation.video.stack_download_one")}
              </button>
            {/if}
          </div>
        {/each}
      </div>

      {#if missingTierFiles.length === 0}
        <p class="text-[11px] text-neutral-500">{locale.t("generation.video.stack_ready")}</p>
      {:else}
        <p class="text-[11px] text-amber-300">
          {locale.t("generation.video.stack_missing", {
            count: missingTierFiles.length,
            total: tierFiles.length,
            size: locale.formatBytes(tierDownloadBytes),
          })}
        </p>
        <button
          type="button"
          onclick={downloadStack}
          disabled={downloadingStack || downloadingFile !== null || turboInstalling}
          class="w-full px-3 py-2 rounded-lg bg-indigo-600 hover:bg-indigo-500 disabled:opacity-50 disabled:hover:bg-indigo-600 text-sm text-white transition-colors"
        >
          {downloadingStack
            ? locale.t("generation.video.stack_downloading")
            : locale.t("generation.video.stack_download", {
                count: missingTierFiles.length,
                size: locale.formatBytes(tierDownloadBytes),
              })}
        </button>
      {/if}

      {#if (downloadingStack || downloadingFile !== null) && dlOrder.length > 0}
        {@render downloadRows()}
      {/if}

      {#if stackError}
        <p class="text-[11px] text-red-400">
          {locale.t("generation.video.stack_download_failed", { error: stackError })}
        </p>
      {/if}
    {/if}
  </div>
  {/if}
  {/if}
</div>

<GalleryPickerModal
  open={pickerSlot !== null}
  title={locale.t("generation.video.pick_for_slot", {
    slot: findSlot(pickerSlot ?? "")?.label ?? "",
  })}
  onselect={(images) => {
    const key = pickerSlot;
    const image = images[0];
    if (key && image) void assignFromGallery(key, image);
  }}
  onclose={() => (pickerSlot = null)}
/>

<GalleryPickerModal
  open={refPickerOpen}
  multiple
  max={refSlotsFree}
  title={locale.t("generation.video.pick_refs_title")}
  onselect={(images) => void assignRefsFromGallery(images)}
  onclose={() => (refPickerOpen = false)}
/>

{#snippet downloadRows()}
  <div class="space-y-1.5">
    {#each dlOrder as filename (filename)}
      {@const entry = dlEntries[filename]}
      {#if entry}
        <div class="space-y-1">
          <div class="flex items-center gap-1.5 text-[10px] text-neutral-400">
            {#if entry.done}
              <svg
                class="w-3 h-3 text-emerald-400 shrink-0"
                fill="none"
                stroke="currentColor"
                viewBox="0 0 24 24"
              >
                <path
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  stroke-width="3"
                  d="M5 13l4 4L19 7"
                />
              </svg>
            {/if}
            <span class="truncate">{entry.label}</span>
            <span class="ml-auto shrink-0 font-mono">
              {locale.formatBytes(entry.downloaded)} / {locale.formatBytes(entry.total)} ({dlPercent(
                entry,
              )}%)
            </span>
          </div>
          <div class="h-1 rounded-full bg-neutral-800 overflow-hidden">
            {#if entry.total > 0}
              <div
                class="h-full rounded-full transition-[width] duration-300 ease-out {entry.done
                  ? 'bg-emerald-400'
                  : 'bg-indigo-400'}"
                style="width: {dlPercent(entry)}%"
              ></div>
            {:else}
              <div class="bg-indigo-400 h-full rounded-full w-1/3 animate-pulse"></div>
            {/if}
          </div>
        </div>
      {/if}
    {/each}
  </div>
{/snippet}
