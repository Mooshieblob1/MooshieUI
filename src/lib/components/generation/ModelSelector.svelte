<script lang="ts">
  import { generation } from "../../stores/generation.svelte.js";
  import { models } from "../../stores/models.svelte.js";
  import { autocomplete } from "../../stores/autocomplete.svelte.js";
  import { locale } from "../../stores/locale.svelte.js";
  import {
    downloadModel,
    findModelByHash,
    hashModelFile,
    getComputeCapability,
    checkNodeAvailable,
    installCustomNode,
    isCustomNodeInstalled,
    listModelFiles,
    getModelInstallDirs,
    moveModelFile,
  } from "../../utils/api.js";
  import { ipcListen } from "../../utils/ipc.js";
  import { onMount, onDestroy, tick, untrack } from "svelte";
  import { connection } from "../../stores/connection.svelte.js";
  import InfoTip from "../ui/InfoTip.svelte";
  import EditableValue from "../ui/EditableValue.svelte";
  import LoraTriggerInput from "./LoraTriggerInput.svelte";
  import { modelCategories } from "../../stores/modelCategories.svelte.js";
  import {
    categoryContrastText,
    filterLoraAutocomplete,
  } from "../../utils/modelCategorySearch.js";
  import { scrollCapture } from "../../utils/scrollCapture.js";
  import { allModelFamilies, familyIsSdxlLike } from "../../utils/modelFamily.js";
  import { architectures } from "../../stores/architectures.svelte.js";
  import {
    encoderMatches,
    findFamily,
    registeredRecommendedModels,
    slotMatches,
    vaeMatches,
    type ArchitectureModelFile,
  } from "../../utils/architectures.js";
  import { NOVELAI_MODELS } from "../../utils/novelaiModels.js";
  import { novelai } from "../../stores/novelai.svelte.js";
  import { COMFY_PARTNER_IMAGE_MODELS } from "../../utils/comfyImageModels.js";
  import { comfyCredits } from "../../stores/comfyCredits.svelte.js";
  import ModelPickerModal from "./ModelPickerModal.svelte";
  import {
    MODEL_PICKER_PINS_KEY,
    MODEL_PICKER_RECENTS_KEY,
    formatPartnerEntryCost,
    recordRecentKey,
    splitModelPath,
    togglePinnedKey,
    type ModelPickerEntry,
  } from "../../utils/modelPicker.js";
  import { resolveAvailableModel } from "../../utils/modelAvailability.js";
  import {
    KREA2_REFUSAL_LORA,
    KREA2_UNCENSORED_ENCODER,
    installedKrea2RefusalLora,
    isKrea2Encoder,
    isKrea2UncensoredEncoder,
    pickKrea2Encoder,
  } from "../../utils/krea2Encoder.js";
  import { installKrea2Uncensored, setKrea2Uncensored } from "../../utils/krea2UncensoredSetup.js";
  import type { ModelFamily } from "../../utils/modelFamily.js";
  import { isFlux1VaeName } from "../../utils/splitVae.js";
  import { planCascadeStageB, sameFiles, withCascadeFiles } from "../../utils/cascade.js";
  import { wanVariant } from "../../utils/wanModels.js";
  import {
    dismissMisplacedModel,
    isSplitOnlyModelInCheckpoints,
    loadDismissedMisplacedModels,
  } from "../../utils/misplacedModel.js";

  interface ModelFile {
    filename: string;
    /** Download URL. Empty string means detection-only — no download attempted. */
    url: string;
    category: string;
    /** AutoV2 hash (first 10 chars of full SHA256, uppercase) — CivitAI-compatible */
    hash?: string;
    clipType?: string;
  }

  interface RecommendedModel {
    label: string;
    /** Total download size (human-readable) shown in the dropdown */
    size: string;
    /** Translation key for computed/semantic size labels such as local-only. */
    sizeKey?: string;
    /** Regular checkpoint model (single file) */
    checkpoint?: ModelFile;
    /** VAE to download alongside the checkpoint */
    vaeModel?: ModelFile;
    /** Split model loading (UNETLoader + CLIPLoader + VAELoader) */
    splitModel?: {
      diffusionModel: ModelFile;
      clipModel: ModelFile & { clipType: string };
      vaeModel: ModelFile;
    };
    /** Auto-apply these settings when selected */
    autoSettings?: {
      steps?: number;
      cfg?: number;
      samplerName?: string;
      scheduler?: string;
      upscaleSteps?: number;
      upscaleDenoise?: number;
      facefixSteps?: number;
    };
    /**
     * Minimum NVIDIA compute capability required (e.g. 8.9 for Ada / Blackwell
     * FP8 native tensor cores). Hides the entry on lower-tier GPUs where the
     * model would either fail to load or run dramatically slower than the
     * non-quantised alternative. `null`/absent = available everywhere.
     */
    minComputeCapability?: number;
    /** Hint shown next to the size in the dropdown to explain the gate. */
    gateHint?: string;
    /** Translation key of a licence or usage note shown under the entry. */
    noticeKey?: string;
    /**
     * When true, the entry is shown only if all components are detected
     * locally (by hash or filename). Used for models we can't redistribute
     * but want to recognise / auto-pair when the user has them on disk.
     */
    detectionOnly?: boolean;
  }

  // Z-Image is conditioned on Qwen3-4B and decodes with the Flux 1 VAE. Marker
  // list mirrors QWEN3_4B_TEXT_ENCODER_MARKERS in src-tauri/src/commands/api.rs.
  const ZIMAGE_ENCODER_MARKERS = ["zimage", "qwen3-4b", "qwen34b", "qwen_3_4b", "qwen3_4b"];
  const ZIMAGE_ENCODER_FILE: ModelFile = {
    filename: "qwen_3_4b.safetensors",
    url: "https://huggingface.co/Comfy-Org/z_image_turbo/resolve/main/split_files/text_encoders/qwen_3_4b.safetensors",
    category: "text_encoders",
  };
  const ZIMAGE_VAE_FILE: ModelFile = {
    filename: "ae.safetensors",
    url: "https://huggingface.co/Comfy-Org/z_image_turbo/resolve/main/split_files/vae/ae.safetensors",
    category: "vae",
  };

  // FLUX 3 Klein conditions on the same stock Qwen3-VL 4B Krea 2 uses, so the
  // Comfy-Org Krea 2 copy (ungated) doubles as its encoder.
  const FLUX3_ENCODER_FILE: ModelFile = {
    filename: "qwen3vl_4b_fp8_scaled.safetensors",
    url: "https://huggingface.co/Comfy-Org/Krea-2/resolve/main/text_encoders/qwen3vl_4b_fp8_scaled.safetensors",
    category: "text_encoders",
  };

  const FLUX2_VAE_FILE: ModelFile = {
    filename: "flux2-vae.safetensors",
    url: "https://huggingface.co/Comfy-Org/vae-text-encorder-for-flux-klein-4b/resolve/main/split_files/vae/flux2-vae.safetensors",
    category: "vae",
  };

  const builtinRecommendedModels: RecommendedModel[] = [
    {
      label: "Juice",
      size: "~6.9 GB",
      checkpoint: {
        filename: "Juice.safetensors",
        url: "https://huggingface.co/Enferlain/juice/resolve/main/noob/2048/v2/21862-seele_pop3.safetensors",
        category: "checkpoints",
      },
      vaeModel: {
        filename: "sdxl_vae.safetensors",
        url: "https://huggingface.co/stabilityai/sdxl-vae/resolve/main/sdxl_vae.safetensors",
        category: "vae",
      },
      autoSettings: {
        steps: 20,
        cfg: 1.4,
        samplerName: "euler_cfg_pp",
        scheduler: "sgm_uniform",
      },
    },
    {
      label: "Anima Base v1.0",
      size: "~5.6 GB",
      splitModel: {
        diffusionModel: {
          filename: "anima-base-v1.0.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/diffusion_models/anima-base-v1.0.safetensors",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/text_encoders/qwen_3_06b_base.safetensors",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/vae/qwen_image_vae.safetensors",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 30,
        cfg: 4,
        samplerName: "er_sde",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      // Distilled Anima: CFG 1 at 8-12 steps. applyModelSpecificPreset keys the
      // same values off the "turbo" variant, so both paths agree.
      label: "Anima Turbo v1.1",
      size: "~5.6 GB",
      splitModel: {
        diffusionModel: {
          filename: "anima-turbo-v1.1.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/diffusion_models/anima-turbo-v1.1.safetensors",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/text_encoders/qwen_3_06b_base.safetensors",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/vae/qwen_image_vae.safetensors",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 10,
        cfg: 1,
        samplerName: "euler",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 5,
      },
    },
    {
      label: "Anima Aesthetic v1.1",
      size: "~5.6 GB",
      splitModel: {
        diffusionModel: {
          filename: "anima-aesthetic-v1.1.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/diffusion_models/anima-aesthetic-v1.1.safetensors",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/text_encoders/qwen_3_06b_base.safetensors",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/vae/qwen_image_vae.safetensors",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 30,
        cfg: 4,
        samplerName: "er_sde",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      label: "Anima Base v1.0 (FP8)",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      minComputeCapability: 8.9,
      gateHint: "Ada / Blackwell only",
      splitModel: {
        diffusionModel: {
          filename: "anima-base-v1.0-fp8.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 30,
        cfg: 4,
        samplerName: "er_sde",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      // Johnny-Z/Anima-Light-Lavender: community Base v1.0 fine-tune, same
      // architecture, encoder and VAE. Detection-only for the diffusion file;
      // the encoder and VAE carry URLs so selecting the entry fetches them.
      label: "Anima Light Lavender",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      splitModel: {
        diffusionModel: {
          filename: "anima-light-lavender.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/text_encoders/qwen_3_06b_base.safetensors",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/vae/qwen_image_vae.safetensors",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 25,
        cfg: 4,
        samplerName: "euler",
        scheduler: "simple",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      label: "Anima Light Lavender (MXFP8)",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      // MXFP8 tensor-core compute is Blackwell-only (10.0+ datacenter / 12.0 consumer).
      minComputeCapability: 10.0,
      gateHint: "Blackwell only",
      splitModel: {
        diffusionModel: {
          filename: "anima-light-lavender_mxfp8.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/text_encoders/qwen_3_06b_base.safetensors",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "https://huggingface.co/circlestone-labs/Anima/resolve/main/split_files/vae/qwen_image_vae.safetensors",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 25,
        cfg: 4,
        samplerName: "euler",
        scheduler: "simple",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      label: "Anima Preview 3",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      splitModel: {
        diffusionModel: {
          filename: "anima-preview3-base.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 30,
        cfg: 4,
        samplerName: "er_sde",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      label: "Anima Preview 3 (FP8)",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      // FP8 native tensor-core compute lands on Ada Lovelace (8.9) and
      // Blackwell (10.0+ datacenter / 12.0 consumer). Earlier GPUs would
      // fall back to BF16 emulation and lose the speed/VRAM advantage that
      // makes this build worthwhile, so we hide the entry on those tiers.
      minComputeCapability: 8.9,
      gateHint: "Ada / Blackwell only",
      splitModel: {
        diffusionModel: {
          filename: "anima-preview3-base-fp8.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 30,
        cfg: 4,
        samplerName: "er_sde",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      label: "Anima Preview 2",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      splitModel: {
        diffusionModel: {
          filename: "anima-preview2.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_06b_base.safetensors",
          url: "",
          category: "text_encoders",
          clipType: "wan",
        },
        vaeModel: {
          filename: "qwen_image_vae.safetensors",
          url: "",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 30,
        cfg: 4,
        samplerName: "er_sde",
        upscaleSteps: 10,
        upscaleDenoise: 0.3,
        facefixSteps: 20,
      },
    },
    {
      // Flux 2 Klein 9B (NVFP4) — detection-only entry. We can't redistribute
      // BFL's weights, but if the user has dropped the three components into
      // their ComfyUI models tree we recognise them and auto-wire the split
      // model + Qwen 3 text encoder + Flux VAE. Resolution by hash via
      // `findModelByHash` handles renamed files, and the unified text-encoder
      // listing in `models.svelte.ts` picks up encoders living under the
      // legacy `clip/` directory (where the user's `qwen_3_8b_fp4mixed`
      // happens to live).
      label: "Flux 2 Klein 9B (NVFP4)",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      splitModel: {
        diffusionModel: {
          filename: "flux-2-klein-9b-nvfp4.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: {
          filename: "qwen_3_8b_fp4mixed.safetensors",
          url: "",
          // Listed under text_encoders so the picker resolves correctly;
          // backend hash lookup also falls through to `clip/`.
          category: "text_encoders",
          // ComfyUI builds the Klein encoder under the flux2 CLIP type, which
          // the Flux.2 Klein registry spec requires.
          clipType: "flux2",
        },
        vaeModel: {
          filename: "flux-vae.safetensors",
          url: "",
          category: "vae",
        },
      },
      autoSettings: {
        steps: 4,
        cfg: 1.0,
        samplerName: "euler",
        scheduler: "simple",
      },
    },
    // FLUX 3 Image Klein. Black Forest Labs' repo is gated, so the DiT needs
    // an HF_TOKEN that has accepted its licence; the encoder and VAE come from
    // ungated Comfy-Org repos (the encoder is the stock Qwen3-VL 4B, shared
    // with Krea 2). INT8 runs on 8 GB cards and on GPUs without FP8.
    {
      label: "FLUX 3 Klein (INT8)",
      size: "~11.4 GB",
      splitModel: {
        diffusionModel: {
          filename: "flux3-image-klein-int8-convrot.safetensors",
          url: "https://huggingface.co/black-forest-labs/flux-3-image-klein-comfy/resolve/main/diffusion_models/flux3-image-klein-int8-convrot.safetensors",
          category: "diffusion_models",
        },
        clipModel: { ...FLUX3_ENCODER_FILE, clipType: "flux3" },
        vaeModel: FLUX2_VAE_FILE,
      },
      autoSettings: {
        steps: 16,
        cfg: 1.0,
        samplerName: "euler",
        scheduler: "simple",
      },
    },
    {
      label: "FLUX 3 Klein Base (INT8)",
      size: "~11.4 GB",
      splitModel: {
        diffusionModel: {
          filename: "flux3-image-klein-base-int8-convrot.safetensors",
          url: "https://huggingface.co/black-forest-labs/flux-3-image-klein-comfy/resolve/main/diffusion_models/flux3-image-klein-base-int8-convrot.safetensors",
          category: "diffusion_models",
        },
        clipModel: { ...FLUX3_ENCODER_FILE, clipType: "flux3" },
        vaeModel: FLUX2_VAE_FILE,
      },
      autoSettings: {
        steps: 50,
        cfg: 3.5,
        samplerName: "euler",
        scheduler: "simple",
      },
    },
    // Stable Cascade stage C, ComfyUI checkpoint format (text encoder and
    // EfficientNet encoder inside). Stage B (~4.6 GB, counted in the size)
    // downloads by itself once Cascade is selected; see ensureCascadeStageB.
    {
      label: "Stable Cascade",
      size: "~13.8 GB",
      checkpoint: {
        filename: "stable_cascade_stage_c.safetensors",
        url: "https://huggingface.co/stabilityai/stable-cascade/resolve/main/comfyui_checkpoints/stable_cascade_stage_c.safetensors",
        category: "checkpoints",
      },
      autoSettings: {
        steps: 20,
        cfg: 4,
        samplerName: "euler_ancestral",
        scheduler: "simple",
      },
    },
    {
      // Z-Image diffusion weights usually arrive from the Model Hub on their
      // own. Detection-only for the diffusion file; the Qwen3-4B encoder and
      // Flux VAE still carry URLs, so selecting the entry fetches them.
      label: "Z-Image Turbo",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      splitModel: {
        diffusionModel: {
          filename: "z_image_turbo_bf16.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: { ...ZIMAGE_ENCODER_FILE, clipType: "lumina2" },
        vaeModel: ZIMAGE_VAE_FILE,
      },
      autoSettings: {
        steps: 8,
        cfg: 1.0,
        samplerName: "euler",
        scheduler: "simple",
      },
    },
    {
      label: "Z-Image Base",
      size: "",
      sizeKey: "common.local",
      detectionOnly: true,
      splitModel: {
        diffusionModel: {
          filename: "z_image_bf16.safetensors",
          url: "",
          category: "diffusion_models",
        },
        clipModel: { ...ZIMAGE_ENCODER_FILE, clipType: "lumina2" },
        vaeModel: ZIMAGE_VAE_FILE,
      },
      autoSettings: {
        steps: 30,
        cfg: 4.0,
        samplerName: "euler",
        scheduler: "normal",
      },
    },
  ];

  // Some LoRAs are trained for strengths well past 2, and negative strengths
  // invert a LoRA (sliders, detail tweakers). ComfyUI's LoraLoader accepts
  // -100..100, so this is a UI range only.
  const LORA_STRENGTH_MIN = -10;
  const LORA_STRENGTH_MAX = 10;
  // The slider itself covers the range people actually use, so a small drag
  // is a small change (0.05 a notch over 0 to 2 instead of -10 to 10). It
  // widens to whole numbers around a value typed in outside that range, and
  // the number next to it still takes anything from -10 to 10.
  const LORA_SLIDER_MIN = 0;
  const LORA_SLIDER_MAX = 2;
  const LORA_SLIDER_STEP = 0.05;

  let showArchitecturePicker = $state(false);
  let showModelInfo = $state(false);
  let dismissedMisplacedModels = $state<Set<string>>(loadDismissedMisplacedModels());
  let movingMisplacedModel = $state(false);
  let moveMisplacedError = $state<string | null>(null);

  const showMisplacedModelAlert = $derived.by(() => {
    void architectures.version;
    if (generation.isNovelAi || generation.isComfyPartner) return false;
    if (generation.mainModelIsFullCheckpoint) return false;
    if (generation.wrongKindMessage("model")) return false;
    if (
      !isSplitOnlyModelInCheckpoints(
        generation.checkpoint,
        generation.useSplitModel,
        generation.modelFamily,
        architectures.list,
      )
    ) {
      return false;
    }
    return !dismissedMisplacedModels.has(generation.checkpoint.trim());
  });

  $effect(() => {
    void generation.checkpoint;
    void generation.useSplitModel;
    moveMisplacedError = null;
  });

  function dismissMisplacedAlert() {
    dismissedMisplacedModels = dismissMisplacedModel(generation.checkpoint);
  }

  async function moveMisplacedCheckpointToDiffusionModels() {
    const checkpointName = generation.checkpoint.trim();
    if (movingMisplacedModel || models.remote || !checkpointName) return;
    movingMisplacedModel = true;
    moveMisplacedError = null;
    try {
      const [ckptFiles, diffDirs] = await Promise.all([
        listModelFiles("checkpoints"),
        getModelInstallDirs("diffusion_models"),
      ]);
      const normalizedTarget = checkpointName.replace(/\\/g, "/");
      const sourceFile =
        ckptFiles.find((f) => f.filename === checkpointName) ??
        ckptFiles.find((f) => f.filename.replace(/\\/g, "/") === normalizedTarget);
      if (!sourceFile) {
        throw new Error(locale.t("generation.model.misplaced_source_missing", { model: checkpointName }));
      }
      if (diffDirs.length === 0) {
        throw new Error(locale.t("generation.model.misplaced_dest_missing"));
      }
      const targetDir =
        diffDirs.find((d) => d.label === sourceFile.directory_label) ?? diffDirs[0];
      const targetFilename =
        sourceFile.filename.split(/[\\/]/).pop() ?? sourceFile.filename;
      await moveModelFile(
        "checkpoints",
        sourceFile.filename,
        sourceFile.directory,
        targetDir.path,
        targetFilename,
        "diffusion_models",
      );
      generation.modelSourceCategory = null;
      generation.useSplitModel = true;
      generation.diffusionModel = targetFilename;
      generation.checkpoint = "";
      await models.refresh();
      await generation.fetchAndApplyModelMetadata("diffusion_models", targetFilename);
      generation.applyModelSpecificPreset();
      generation.saveSettings();
    } catch (e) {
      moveMisplacedError = e instanceof Error ? e.message : String(e);
    } finally {
      movingMisplacedModel = false;
    }
  }

  // Read-only views of the store state that App.svelte's detection effect fills in.
  const modelSpec = $derived(generation.modelSpec);
  const modelSpecUnavailable = $derived(generation.modelSpecUnavailable);

  /** ModelSpec fields the info panel gives a dedicated row to. */
  const RENDERED_MODEL_SPEC_FIELDS = new Set([
    "thumbnail",
    "title",
    "author",
    "date",
    "description",
    "architecture",
    "implementation",
    "sai_model_spec",
    "resolution",
    "prediction_type",
    "trigger_phrase",
    "usage_hint",
    "preprocessor",
    "encoder_layer",
    "merged_from",
    "hash_sha256",
    "tags",
    "license",
  ]);

  /**
   * Fields the file declared that have no dedicated row — rendered verbatim so a
   * non-standard or newly added ModelSpec key is never silently dropped. Driven
   * by `modelspec_keys` so derived backend keys (family, recommended_vae, ...)
   * stay out of the list.
   */
  const extraModelSpecFields = $derived.by(() => {
    const declared = modelSpec?.modelspec_keys;
    if (!declared) return [];
    return declared
      .split(",")
      .map((field) => field.trim())
      .filter((field) => field && !RENDERED_MODEL_SPEC_FIELDS.has(field))
      .map((field) => ({ field, value: modelSpec?.[field] ?? "" }))
      .filter((entry) => entry.value !== "");
  });

  /** A ModelSpec thumbnail is a base64 data URI; ignore anything else. */
  const modelSpecThumbnail = $derived(
    modelSpec?.thumbnail?.startsWith("data:image/") ? modelSpec.thumbnail : null
  );

  /** Strip HTML tags and convert to readable plain text. */
  function stripHtml(html: string): string {
    return html
      .replace(/<br\s*\/?>/gi, "\n")
      .replace(/<\/p>/gi, "\n")
      .replace(/<hr\s*\/?>/gi, "\n---\n")
      .replace(/<a[^>]+href="([^"]*)"[^>]*>[^<]*<\/a>/gi, "$1")
      .replace(/<[^>]+>/g, "")
      .replace(/&amp;/g, "&")
      .replace(/&lt;/g, "<")
      .replace(/&gt;/g, ">")
      .replace(/&quot;/g, '"')
      .replace(/&#39;/g, "'")
      .replace(/\n{3,}/g, "\n\n")
      .trim();
  }

  function currentFamilyOverride(): ModelFamily | null {
    const modelKey = generation.currentModelMetadataKey();
    return modelKey ? generation.modelFamilyOverrides[modelKey] ?? null : null;
  }

  function architectureBadgeLabel(): string {
    if (!generation.currentModelMetadataKey()) return "";
    const manualOverride = currentFamilyOverride();
    if (manualOverride) return manualOverride;
    if (generation.isModelMetadataLoading) return locale.t("generation.model.architecture_detecting");
    return generation.modelFamily === "unknown" ? "undefined" : generation.modelFamily;
  }

  function applyCurrentModelFamilyOverride(family: ModelFamily | null): void {
    const modelKey = generation.currentModelMetadataKey();
    if (!modelKey) return;

    showArchitecturePicker = false;
    generation.setModelFamilyOverride(modelKey, family);

    if (family) {
      generation.prepareManualOverride(modelKey);
      generation.applyModelMetadata({
        modelspecPredictionType: null,
        modelspecPredictKey: null,
        modelspecHeaderVPred: false,
        modelFamily: family,
        modelIsSdxlLike: familyIsSdxlLike(family),
        modelTurboVariant: "none",
        modelRecommendedVae: null,
        modelRecommendedClipModel: null,
        modelRecommendedClipType: null,
      });
      generation.applyModelSpecificPreset();
      return;
    }

    // Clearing the override changes generation.modelFamilyOverrides, which the
    // App-level detection effect tracks — it re-runs the backend fetch for us.
    generation.invalidateModelMetadataCache();
  }

  // Krea 2 only works with the Qwen3-VL 4B text encoder (see utils/krea2Encoder.ts).
  const KREA2_ENCODER_FILE: ModelFile = FLUX3_ENCODER_FILE;
  const KREA2_VAE_FILE: ModelFile = {
    filename: "qwen_image_vae.safetensors",
    url: "https://huggingface.co/Comfy-Org/Krea-2/resolve/main/vae/qwen_image_vae.safetensors",
    category: "vae",
  };

  function isZImageEncoder(filename: string | null | undefined): boolean {
    if (!filename) return false;
    const lower = filename.toLowerCase();
    return ZIMAGE_ENCODER_MARKERS.some((marker) => lower.includes(marker));
  }

  /**
   * Split families that only work with one specific text encoder. Their
   * diffusion weights usually arrive alone (Model Hub, CivitAI), so the
   * matching encoder, and the VAE when none fits, is fetched automatically.
   */
  interface RequiredSplitEncoder {
    label: string;
    clipType: string;
    isEncoder: (filename: string | null | undefined) => boolean;
    encoderFile: ModelFile;
    isVae: (filename: string) => boolean;
    vaeFile: ModelFile;
    /** Further files a registered architecture needs: its model slots
     *  (sent as `architecture_files[key]`) and the current mode's fixed files. */
    extraFiles?: RequiredExtraFile[];
  }

  interface RequiredExtraFile {
    /** Model slot key; absent for a mode file loaded by its fixed name. */
    key?: string;
    label: string;
    category: string;
    matches: (filename: string) => boolean;
    /** Absent when the file cannot be downloaded (the generate-time check explains). */
    file?: ModelFile;
  }

  function architectureModelFile(file: ArchitectureModelFile): ModelFile {
    return {
      filename: file.filename,
      url: file.url,
      category: file.category,
      // AutoV2 (first 10 hex of the SHA-256), so a renamed copy still counts as installed.
      hash: file.sha256 ? file.sha256.slice(0, 10).toUpperCase() : undefined,
    };
  }

  /** Installed files in a ComfyUI model folder. */
  function installedIn(category: string): string[] {
    switch (category) {
      case "text_encoders":
        return models.textEncoders;
      case "vae":
        return models.vaes;
      case "diffusion_models":
        return models.diffusionModels;
      case "loras":
        return models.loras;
      case "checkpoints":
        return models.checkpoints;
      default:
        return models.serverModels[category] ?? [];
    }
  }

  /**
   * The requirement of a registered architecture (src-tauri/src/architectures):
   * its encoder and VAE when it ships downloads for them, plus its model slots
   * and the current mode's fixed files. Null when it declares none of those.
   */
  function registeredRequirement(family: ModelFamily, mode: string): RequiredSplitEncoder | null {
    const found = findFamily(family);
    if (!found) return null;
    const { arch } = found;
    const encoder = found.family.text_encoder ?? arch.text_encoder;
    const vae = found.family.vae ?? arch.vae;
    const extraFiles: RequiredExtraFile[] = [
      ...arch.model_slots.map((slot) => ({
        key: slot.key,
        label: slot.label,
        category: slot.category,
        matches: (filename: string) => slotMatches(slot, filename),
        file: slot.download ? architectureModelFile(slot.download) : undefined,
      })),
      ...(arch.modes.find((m) => m.mode === mode)?.required_files ?? []).map((file) => ({
        label: file.filename,
        category: file.category,
        matches: (filename: string) =>
          (filename.split(/[\\/]/).pop() ?? filename).toLowerCase() === file.filename.toLowerCase(),
        file: architectureModelFile(file),
      })),
    ];
    if (!encoder?.download && extraFiles.length === 0) return null;
    // Without an encoder download, keep whatever encoder is picked: the
    // requirement then only covers the extra files.
    const keepEncoder = !encoder?.download;
    return {
      label: found.family.label,
      clipType: encoder?.clip_type ?? generation.clipType ?? "",
      isEncoder: (filename) => (keepEncoder ? true : !!encoder && encoderMatches(encoder, filename)),
      encoderFile: encoder?.download
        ? architectureModelFile(encoder.download)
        : { filename: "", url: "", category: "text_encoders" },
      isVae: (filename) => (vae?.download ? vaeMatches(vae, filename) : true),
      vaeFile: vae?.download
        ? architectureModelFile(vae.download)
        : { filename: "", url: "", category: "vae" },
      extraFiles,
    };
  }

  /** Curated entries plus the Model Hub entries of registered architectures. */
  const recommendedModels: RecommendedModel[] = $derived.by(() => {
    void architectures.version;
    const registered = registeredRecommendedModels().flatMap(({ arch, family, model }) => {
      const encoder = family.text_encoder ?? arch.text_encoder;
      const vae = family.vae ?? arch.vae;
      const autoSettings = family.sampling
        ? {
            steps: family.sampling.steps,
            cfg: family.sampling.cfg,
            samplerName: family.sampling.sampler,
            scheduler: family.sampling.scheduler,
          }
        : undefined;
      // A registered architecture can carry a licence note, keyed by its id.
      const noticeKey = `generation.model.notice.${arch.id}`;
      const notice = locale.t(noticeKey) !== noticeKey ? noticeKey : undefined;

      if (!arch.split_only && model.diffusion_model.category === "checkpoints") {
        const entry: RecommendedModel = {
          label: model.label,
          size: model.size,
          minComputeCapability: model.min_compute_capability ?? undefined,
          checkpoint: architectureModelFile(model.diffusion_model),
          autoSettings,
        };
        if (notice) entry.noticeKey = notice;
        return [entry];
      }

      if (!encoder?.download || !vae?.download) return [];
      const entry: RecommendedModel = {
        label: model.label,
        size: model.size,
        minComputeCapability: model.min_compute_capability ?? undefined,
        splitModel: {
          diffusionModel: architectureModelFile(model.diffusion_model),
          clipModel: { ...architectureModelFile(encoder.download), clipType: encoder.clip_type },
          vaeModel: architectureModelFile(vae.download),
        },
        autoSettings,
      };
      if (notice) entry.noticeKey = notice;
      return [entry];
    });
    return [...builtinRecommendedModels, ...registered];
  });

  const ZIMAGE_REQUIREMENT: RequiredSplitEncoder = {
    label: "Z-Image",
    clipType: "lumina2",
    isEncoder: isZImageEncoder,
    encoderFile: ZIMAGE_ENCODER_FILE,
    isVae: isFlux1VaeName,
    vaeFile: ZIMAGE_VAE_FILE,
  };

  const FLUX3_REQUIREMENT: RequiredSplitEncoder = {
    label: "FLUX 3 Klein",
    clipType: "flux3",
    isEncoder: isKrea2Encoder,
    encoderFile: FLUX3_ENCODER_FILE,
    isVae: (filename) => /flux2[-_]vae/i.test(filename),
    vaeFile: FLUX2_VAE_FILE,
  };

  const REQUIRED_SPLIT_ENCODERS: Partial<Record<ModelFamily, RequiredSplitEncoder>> = {
    krea2: {
      label: "Krea 2",
      clipType: "krea2",
      isEncoder: isKrea2Encoder,
      encoderFile: KREA2_ENCODER_FILE,
      isVae: (filename) => filename.toLowerCase().includes("qwen"),
      vaeFile: KREA2_VAE_FILE,
    },
    zit: ZIMAGE_REQUIREMENT,
    zib: ZIMAGE_REQUIREMENT,
    flux3klein: FLUX3_REQUIREMENT,
    flux3kleinbase: FLUX3_REQUIREMENT,
  };

  let requiredEncoderEnsureRunning = false;
  // Requirements whose auto-download failed this session. Not retried until the
  // app restarts, so an offline machine does not loop on the download.
  const requiredEncoderFailed = new Set<string>();

  /**
   * Runs after model metadata is applied for a family in
   * REQUIRED_SPLIT_ENCODERS. Ensures its encoder is selected, preferring one
   * already on disk, and auto-downloads whatever encoder/VAE is missing.
   */
  async function ensureRequiredSplitEncoder(req: RequiredSplitEncoder) {
    // An empty inventory (not fetched yet, or ComfyUI unreachable) must not
    // read as "nothing installed" and trigger a multi-GB download.
    if (requiredEncoderEnsureRunning || !generation.useSplitModel) return;
    if (models.loading || !Object.keys(models.serverModels).length) return;

    const current = generation.clipModel;
    const keepsEncoder = !req.encoderFile.filename;
    const existing = keepsEncoder
      ? current
      : req === REQUIRED_SPLIT_ENCODERS.krea2
        ? pickKrea2Encoder(models.textEncoders, current, generation.krea2UncensoredEncoder)
        : current && req.isEncoder(current) && models.textEncoders.includes(current)
          ? current
          : models.textEncoders.find((f) => req.isEncoder(f));
    if (existing && !keepsEncoder) {
      if (generation.clipModel !== existing || generation.clipType !== req.clipType) {
        generation.clipModel = existing;
        generation.clipType = req.clipType;
        generation.saveSettings();
      }
    }

    const files: { file: ModelFile; label: string }[] = [];
    if (!existing && req.encoderFile.filename) {
      files.push({ file: req.encoderFile, label: locale.t('generation.model.downloading_text_encoder') });
    }
    if (req.vaeFile.filename && !models.vaes.some(req.isVae)) {
      files.push({ file: req.vaeFile, label: locale.t('generation.model.downloading_vae') });
    }
    // Registered architecture slots: keep a matching pick, else the first
    // matching installed file, else download it.
    const slotPicks: Record<string, string> = {};
    for (const extra of req.extraFiles ?? []) {
      const installed = installedIn(extra.category);
      const kept = extra.key ? generation.architectureFiles[extra.key] : undefined;
      const pick =
        kept && installed.includes(kept) && extra.matches(kept) ? kept : installed.find(extra.matches);
      if (pick) {
        if (extra.key) slotPicks[extra.key] = pick;
      } else if (extra.file?.url) {
        files.push({ file: extra.file, label: locale.t('generation.model.downloading_file', { name: extra.label }) });
      }
    }
    const slotKeys = Object.keys(slotPicks);
    if (slotKeys.some((key) => generation.architectureFiles[key] !== slotPicks[key])) {
      generation.architectureFiles = { ...generation.architectureFiles, ...slotPicks };
    }
    if (files.length === 0) return;

    // Nothing suitable installed — auto-download. Skip if another batch
    // download already owns the progress UI; the generate-time guard still
    // catches the misconfiguration with an actionable message.
    if (downloading !== null || models.remote || requiredEncoderFailed.has(req.label)) return;

    requiredEncoderEnsureRunning = true;
    downloading = req.label;
    downloadError = "";
    const seeded: Record<string, DlEntry> = {};
    const order: string[] = [];
    for (const { file, label } of files) {
      seeded[file.filename] = { filename: file.filename, label, downloaded: 0, total: 0, done: false };
      order.push(file.filename);
    }
    dlEntries = seeded;
    dlOrder = order;
    try {
      await Promise.all(
        files.map(async ({ file }) => {
          await downloadModel(file.url, file.category, file.filename);
          await cacheHashAfterDownload(file);
        }),
      );
      await models.refresh();
      if (!existing && req.encoderFile.filename) {
        generation.clipModel = req.encoderFile.filename;
        generation.clipType = req.clipType;
      }
      if (files.some(({ file }) => file === req.vaeFile) && !req.isVae(generation.vae)) {
        generation.vae = req.vaeFile.filename;
      }
      const downloadedSlots: Record<string, string> = {};
      for (const extra of req.extraFiles ?? []) {
        if (extra.key && extra.file && files.some(({ file }) => file === extra.file)) {
          downloadedSlots[extra.key] = extra.file.filename;
        }
      }
      if (Object.keys(downloadedSlots).length) {
        generation.architectureFiles = { ...generation.architectureFiles, ...downloadedSlots };
      }
      generation.saveSettings();
      downloading = null;
      dlEntries = {};
      dlOrder = [];
    } catch (e) {
      console.error(`Failed to download ${req.label} text encoder:`, e);
      requiredEncoderFailed.add(req.label);
      downloadError = `Download failed: ${e}`;
      setTimeout(() => {
        downloading = null;
        downloadError = "";
        dlEntries = {};
        dlOrder = [];
      }, 4000);
    } finally {
      requiredEncoderEnsureRunning = false;
    }
  }

  let cascadeEnsureRunning = false;
  let cascadeDownloadFailed = false;

  /**
   * Stable Cascade needs stage B next to the stage C model the user picked.
   * Uses an installed one (checkpoint, or diffusion model + stage A) and
   * downloads the official all-in-one stage B checkpoint when none is there.
   */
  async function ensureCascadeStageB() {
    if (cascadeEnsureRunning) return;
    if (models.loading || !Object.keys(models.serverModels).length) return;
    const plan = planCascadeStageB(
      { checkpoints: models.checkpoints, diffusionModels: models.diffusionModels, vaes: models.vaes },
      generation.architectureFiles,
    );
    if (plan.files) {
      const next = withCascadeFiles(generation.architectureFiles, plan.files);
      if (!sameFiles(next, generation.architectureFiles)) {
        generation.architectureFiles = next;
        generation.saveSettings();
      }
      return;
    }
    if (downloading !== null || models.remote || cascadeDownloadFailed) return;

    cascadeEnsureRunning = true;
    downloading = "Stable Cascade";
    downloadError = "";
    const seeded: Record<string, DlEntry> = {};
    for (const file of plan.download) {
      seeded[file.filename] = {
        filename: file.filename,
        label: locale.t('generation.model.downloading_file', { name: "Stable Cascade stage B" }),
        downloaded: 0,
        total: 0,
        done: false,
      };
    }
    dlEntries = seeded;
    dlOrder = plan.download.map((f) => f.filename);
    try {
      for (const file of plan.download) {
        await downloadModel(file.url, file.category, file.filename);
        await cacheHashAfterDownload(file);
      }
      await models.refresh();
      downloading = null;
      dlEntries = {};
      dlOrder = [];
    } catch (e) {
      console.error("Failed to download Stable Cascade stage B:", e);
      cascadeDownloadFailed = true;
      downloadError = `Download failed: ${e}`;
      setTimeout(() => {
        downloading = null;
        downloadError = "";
        dlEntries = {};
        dlOrder = [];
      }, 4000);
    } finally {
      cascadeEnsureRunning = false;
    }
    // Pick up what just arrived.
    if (!cascadeDownloadFailed) void ensureCascadeStageB();
  }

  $effect(() => {
    if (generation.modelFamily === "cascade") {
      // Re-run when the inventory changes.
      void models.checkpoints;
      void models.diffusionModels;
      void models.vaes;
      void ensureCascadeStageB();
    }
  });

  // Family detection itself lives in an App.svelte $effect (it has to run while
  // this panel is collapsed). The encoder download stays here because it drives
  // this component's progress rows, so it only runs while the panel is open.
  $effect(() => {
    void architectures.version;
    const req =
      REQUIRED_SPLIT_ENCODERS[generation.modelFamily] ??
      registeredRequirement(generation.modelFamily, generation.mode);
    // A Wan image-to-video file cannot make images: no encoder download for it.
    const unusableWan = generation.isWan && wanVariant(generation.diffusionModel) === "notTextToImage";
    if (req && generation.useSplitModel && !unusableWan) {
      void ensureRequiredSplitEncoder(req);
    }
  });

  let showModelPicker = $state(false);
  let showLoraDropdown = $state<number | null>(null);
  let loraSearches = $state<Record<number, string>>({});
  let activeLoraDropdownListEl = $state<HTMLDivElement | null>(null);
  let downloading = $state<string | null>(null);
  let downloadError = $state("");
  let modelSelectorRootEl = $state<HTMLDivElement | null>(null);
  let architecturePickerEl = $state<HTMLDivElement | null>(null);

  function readKeyList(storageKey: string): string[] {
    try {
      const raw = JSON.parse(localStorage.getItem(storageKey) ?? "[]");
      return Array.isArray(raw) ? raw.filter((v): v is string => typeof v === "string") : [];
    } catch {
      return [];
    }
  }

  let pinnedModelKeys = $state<string[]>(readKeyList(MODEL_PICKER_PINS_KEY));
  let recentModelKeys = $state<string[]>(readKeyList(MODEL_PICKER_RECENTS_KEY));

  function persistKeyList(storageKey: string, list: string[]) {
    try {
      localStorage.setItem(storageKey, JSON.stringify(list));
    } catch {}
  }

  function handleToggleModelPin(key: string) {
    pinnedModelKeys = togglePinnedKey(pinnedModelKeys, key);
    persistKeyList(MODEL_PICKER_PINS_KEY, pinnedModelKeys);
  }

  function recordRecentSelection(key: string) {
    recentModelKeys = recordRecentKey(recentModelKeys, key);
    persistKeyList(MODEL_PICKER_RECENTS_KEY, recentModelKeys);
  }

  /**
   * Detected NVIDIA compute capability. `null` until probed; remains `null`
   * on non-NVIDIA systems / when nvidia-smi is unavailable. We surface gated
   * recommended models (e.g. FP8-only builds) only when this is known to
   * meet or exceed the entry's `minComputeCapability` — never optimistically
   * (so AMD/Intel/CPU users don't see entries they can't run).
   */
  let computeCapability = $state<number | null>(null);

  // Wan 2.2 A14B: say which low-noise file finishes the high-noise model, or
  // that one is missing. Image-to-video Wan files cannot make an image at all.
  const wanSplitVariant = $derived(
    generation.useSplitModel && generation.isWan ? wanVariant(generation.diffusionModel) : null,
  );
  const wanPairedLowNoise = $derived(wanSplitVariant === "a14bHigh" ? generation.wanLowNoisePartner : null);

  // NVFP4 weights only run natively on Blackwell (compute capability 10.0+).
  // Warn owners of older NVIDIA GPUs that they need the FP8 build instead.
  const showNvfp4Warning = $derived(
    generation.useSplitModel &&
      (generation.diffusionModel ?? "").toLowerCase().includes("nvfp4") &&
      computeCapability !== null &&
      computeCapability < 10.0
  );

  // Shown under the text-encoder picker when a Krea 2 model is paired with an
  // encoder that will fail at generation time (wrong conditioning size).
  const showKrea2EncoderWarning = $derived(
    generation.useSplitModel &&
      generation.modelFamily === "krea2" &&
      !isKrea2Encoder(generation.clipModel)
  );

  // Krea 2 uncensored mode: offered whenever a Krea 2 model is detected,
  // downloaded on request and applied straight away.
  const showKrea2Uncensored = $derived(generation.useSplitModel && generation.modelFamily === "krea2");
  const krea2UncensoredInstalled = $derived(models.textEncoders.find(isKrea2UncensoredEncoder) ?? null);
  // Uncensored mode = the uncensored encoder plus the refusal-reduction LoRA,
  // which generation.outgoingLoras() adds to Krea 2 requests while it is on.
  const krea2UncensoredOn = $derived(
    generation.krea2UncensoredEncoder && isKrea2UncensoredEncoder(generation.clipModel),
  );
  const krea2RefusalLoraInstalled = $derived(installedKrea2RefusalLora(models.loras));
  const krea2UncensoredMissing = $derived([
    ...(krea2UncensoredInstalled
      ? []
      : [{ file: KREA2_UNCENSORED_ENCODER, label: "generation.model.downloading_uncensored_encoder" }]),
    ...(krea2RefusalLoraInstalled
      ? []
      : [{ file: KREA2_REFUSAL_LORA, label: "generation.model.downloading_refusal_lora" }]),
  ]);
  const krea2UncensoredMissingBytes = $derived(
    krea2UncensoredMissing.reduce((sum, { file }) => sum + file.bytes, 0),
  );
  const krea2UncensoredProgress = $derived.by(() => {
    const entries = krea2UncensoredMissing.map(({ file }) => dlEntries[file.filename]).filter(Boolean);
    if (!entries.length) return null;
    const total = entries.reduce((sum, e) => sum + e.total, 0);
    return total > 0 ? Math.round((entries.reduce((sum, e) => sum + e.downloaded, 0) / total) * 100) : 0;
  });

  /** Switch uncensored mode, selecting the matching installed encoder. */
  /** Download whatever uncensored mode is missing, then turn it on. */
  async function downloadKrea2Uncensored() {
    const missing = krea2UncensoredMissing;
    if (downloading !== null || models.remote || !missing.length) return;
    downloading = missing[0].file.filename;
    downloadError = "";
    dlEntries = Object.fromEntries(
      missing.map(({ file, label }) => [
        file.filename,
        { filename: file.filename, label: locale.t(label), downloaded: 0, total: file.bytes, done: false },
      ]),
    );
    dlOrder = missing.map(({ file }) => file.filename);
    try {
      await installKrea2Uncensored((file) => cacheHashAfterDownload(file));
      downloading = null;
      dlEntries = {};
      dlOrder = [];
    } catch (e) {
      console.error("Failed to download Krea 2 uncensored mode:", e);
      downloadError = `Download failed: ${e}`;
      setTimeout(() => {
        downloading = null;
        downloadError = "";
        dlEntries = {};
        dlOrder = [];
      }, 4000);
    }
  }

  // INT8-Fast (ComfyUI-INT8-Fast) node availability probe.
  // null = not yet probed / disconnected; false = installed but node absent;
  // true = ready. We never auto-enable the setting, only auto-clear it when
  // the node goes away (consistent with NAG/APG pattern in SamplerSettings).
  const INT8_FAST_NODE_CLASS = "OTUNetLoaderW8A8";
  const INT8_FAST_GIT_URL = "https://github.com/BobJohnson24/ComfyUI-INT8-Fast.git";
  const INT8_FAST_PACKAGE_NAME = "ComfyUI-INT8-Fast";

  let int8FastAvailable = $state<boolean | null>(null);
  let int8FastInstalling = $state(false);
  let int8FastInstallError = $state<string | null>(null);

  // GGUF diffusion models route through UnetLoaderGGUF and are already
  // optimized — INT8-Fast has no effect on them and must be disabled.
  const isGgufDiffusionModel = $derived(
    generation.useSplitModel && /\.gguf$/i.test(generation.diffusionModel ?? "")
  );

  // Auto-suggest hint: shown when the diffusion model filename looks like an
  // INT8-ConvRot file but the toggle is off. We only suggest — never silently
  // enable — to avoid surprising users who picked the file for another reason.
  // FLUX 3 Klein is left out: core ComfyUI loads its ConvRot files through the
  // plain UNETLoader (Black Forest Labs' own templates do), and INT8-Fast has
  // no FLUX 3 model type.
  const showInt8FastHint = $derived(
    generation.useSplitModel &&
      !generation.int8FastEnabled &&
      !generation.isFlux3 &&
      !isGgufDiffusionModel &&
      /int8/i.test(generation.diffusionModel ?? "") &&
      /convrot/i.test(generation.diffusionModel ?? "")
  );

  // Force INT8-Fast off whenever a .gguf diffusion model is selected.
  $effect(() => {
    if (isGgufDiffusionModel && generation.int8FastEnabled) {
      generation.int8FastEnabled = false;
      generation.saveSettings();
    }
  });

  $effect(() => {
    if (!connection.connected) return;
    void (async () => {
      const available = await checkNodeAvailable(INT8_FAST_NODE_CLASS).catch(() => null);
      int8FastAvailable = available;
      // Clear a persisted-but-now-unavailable setting to avoid broken workflows.
      if (available === false && generation.int8FastEnabled) {
        generation.int8FastEnabled = false;
        generation.saveSettings();
      }
    })();
  });

  async function handleInt8FastInstall() {
    int8FastInstalling = true;
    int8FastInstallError = null;
    try {
      await installCustomNode(INT8_FAST_GIT_URL, INT8_FAST_PACKAGE_NAME);
      // Re-probe after install so the UI updates immediately.
      int8FastAvailable = await checkNodeAvailable(INT8_FAST_NODE_CLASS).catch(() => null);
    } catch (e) {
      int8FastInstallError = `${e}`;
    } finally {
      int8FastInstalling = false;
    }
  }

  // Per-file download progress. Keyed by filename so parallel downloads of
  // different components (diffusion model / text encoder / VAE) each have
  // their own tracked row that stays visible until the whole batch completes.
  interface DlEntry {
    filename: string;
    label: string;
    downloaded: number;
    total: number;
    done: boolean;
  }
  let dlEntries = $state<Record<string, DlEntry>>({});
  // Preserve a stable render order (the order downloads were started).
  let dlOrder = $state<string[]>([]);

  // Hash-based model detection: maps "category::hash" -> resolved filename on disk
  let hashResolved = $state<Record<string, string>>({});


  function dlPercent(e: DlEntry): number {
    return e.total > 0 ? Math.round((e.downloaded / e.total) * 100) : 0;
  }

  /** Load cached model hashes from localStorage */
  function loadCachedHashes(): Record<string, string> {
    try {
      return JSON.parse(localStorage.getItem(`modelHashes:${models.cacheScope}`) || "{}");
    } catch { return {}; }
  }

  /** Save a hash mapping to localStorage */
  function cacheHash(category: string, filename: string, hash: string) {
    const cached = loadCachedHashes();
    cached[`${category}::${hash}`] = filename;
    localStorage.setItem(`modelHashes:${models.cacheScope}`, JSON.stringify(cached));
  }

  /** Resolve recommended models by hash on mount */
  async function resolveModelHashes() {
    const scope = models.cacheScope;
    hashResolved = {};
    if (!scope || models.remote) return;
    const allFiles: ModelFile[] = [];
    for (const rec of recommendedModels) {
      if (rec.checkpoint?.hash) allFiles.push(rec.checkpoint);
      if (rec.vaeModel?.hash) allFiles.push(rec.vaeModel);
      if (rec.splitModel) {
        if (rec.splitModel.diffusionModel.hash) allFiles.push(rec.splitModel.diffusionModel);
        if (rec.splitModel.clipModel.hash) allFiles.push(rec.splitModel.clipModel);
        if (rec.splitModel.vaeModel.hash) allFiles.push(rec.splitModel.vaeModel);
      }
    }

    // Also check locally cached hashes (from previous downloads)
    const cached = loadCachedHashes();
    const resolved: Record<string, string> = {};

    // One lookup per category and hash: several entries share an encoder or VAE.
    const pending = new Map<string, ModelFile>();
    for (const f of allFiles) {
      if (!f.hash) continue;
      const key = `${f.category}::${f.hash}`;
      if (cached[key]) {
        resolved[key] = cached[key];
      } else if (!pending.has(key)) {
        pending.set(key, f);
      }
    }
    if (scope === models.cacheScope) hashResolved = { ...resolved };

    // Each lookup hashes a whole model folder on the host. Run them one at a
    // time: in browser mode every request holds one of the browser's six
    // connections to the server, and a dozen parallel scans left none for
    // starting ComfyUI or loading the model lists.
    for (const [key, f] of pending) {
      if (scope !== models.cacheScope) return;
      try {
        const found = await findModelByHash(f.category, f.hash!);
        if (found) {
          resolved[key] = found;
          if (scope === models.cacheScope) {
            cacheHash(f.category, found, f.hash!);
            hashResolved = { ...resolved };
          }
        }
      } catch (e) {
        console.warn(`Hash lookup failed for ${f.filename}:`, e);
      }
    }
  }

  $effect(() => {
    const scope = models.cacheScope;
    if (scope) untrack(() => { void resolveModelHashes(); });
  });

  function availableFilename(f: ModelFile, modelList: string[]): string | undefined {
    const cached = f.hash ? hashResolved[`${f.category}::${f.hash}`] : undefined;
    return resolveAvailableModel(f.filename, modelList, cached);
  }

  function isModelFileInstalled(f: ModelFile, modelList: string[]): boolean {
    return availableFilename(f, modelList) !== undefined;
  }

  function resolvedFilename(f: ModelFile): string {
    return availableFilename(f, modelListForCategory(f.category)) ?? f.filename;
  }

  function isLocalOnly(f: ModelFile): boolean {
    return availableFilename(f, models.localOnly[f.category] ?? []) !== undefined;
  }

  function recommendedFiles(rec: RecommendedModel): ModelFile[] {
    if (rec.splitModel) return [rec.splitModel.diffusionModel, rec.splitModel.clipModel, rec.splitModel.vaeModel];
    return [rec.checkpoint, rec.vaeModel].filter((file): file is ModelFile => !!file);
  }

  function recommendedLocalOnly(rec: RecommendedModel): boolean {
    const files = recommendedFiles(rec);
    return files.some(isLocalOnly) && files.every((file) =>
      isModelFileInstalled(file, modelListForCategory(file.category)) || isLocalOnly(file));
  }

  /** True when every component of `rec` that has no download URL is on disk. */
  function detectedLocally(rec: RecommendedModel): boolean {
    return recommendedFiles(rec)
      .filter((file) => !file.url)
      .every((file) => isModelFileInstalled(file, modelListForCategory(file.category)) || isLocalOnly(file));
  }

  function unavailableMessage(files: ModelFile[]): string {
    return locale.t(models.remote ? "generation.model.external_missing" : "generation.model.local_unavailable_detail", {
      files: files.map((file) => `${file.category}/${file.filename}`).join(", "),
    });
  }

  /**
   * ComfyUI has not listed its models yet (starting, restarting after an
   * update or node install, or stopped). The inventory is empty because
   * nothing answered, not because nothing is installed, so the picker must not
   * read it as "download everything". NovelAI models don't need ComfyUI.
   */
  const waitingForComfyUi = $derived(!models.inventoryReady);

  // Drop the "wait for ComfyUI" notice once it answers, so the next pick runs.
  $effect(() => {
    if (!waitingForComfyUi && downloadError === locale.t("generation.model.waiting_comfyui_download")) {
      untrack(() => (downloadError = ""));
    }
  });

  $effect(() => {
    void comfyCredits.ensureLoaded();
  });

  const unavailableSelection = $derived.by(() => {
    if (generation.isNovelAi || generation.isComfyPartner || models.loading || !Object.keys(models.serverModels).length) return [];
    const selections = generation.useSplitModel
      ? [
          { category: generation.modelSourceCategory ?? "diffusion_models", filename: generation.diffusionModel },
          { category: "text_encoders", filename: generation.clipModel },
          { category: "vae", filename: generation.vae },
        ]
      : [
          { category: generation.modelSourceCategory ?? "checkpoints", filename: generation.checkpoint },
          { category: "vae", filename: generation.vae },
        ];
    return selections.filter(({ category, filename }) => filename && !(models.serverModels[category] ?? [])
      .some((available) => available.replace(/\\/g, "/") === filename.replace(/\\/g, "/")))
      .map(({ category, filename }) => `${category}/${filename}`);
  });

  /** After downloading a model file, compute its hash and cache it */
  async function cacheHashAfterDownload(f: ModelFile) {
    const scope = models.cacheScope;
    if (models.remote) return;
    try {
      const result = await hashModelFile(f.category, f.filename);
      if (scope !== models.cacheScope) return;
      // Cache the AutoV2 hash (CivitAI-compatible, first 10 chars of SHA256)
      cacheHash(f.category, f.filename, result.autov2);
      hashResolved = { ...hashResolved, [`${f.category}::${result.autov2}`]: f.filename };
    } catch (e) {
      console.warn(`Failed to hash ${f.filename} after download:`, e);
    }
  }

  let unlistenDownload: (() => void) | null = null;

  function handleDocumentPointerDown(event: PointerEvent) {
    const target = event.target;
    if (!(target instanceof Node)) return;
    if (showArchitecturePicker && architecturePickerEl && !architecturePickerEl.contains(target)) {
      showArchitecturePicker = false;
    }
    if (modelSelectorRootEl?.contains(target)) return;
    showLoraDropdown = null;
  }

  function handleDocumentKeydown(event: KeyboardEvent) {
    if (event.key !== "Escape") return;
    showArchitecturePicker = false;
    showLoraDropdown = null;
  }

  onMount(async () => {
    // Retry if App.svelte's load ran before a browser-mode login.
    void architectures.load();
    // Decides whether the NovelAI models are offered at all.
    void novelai.refresh();
    document.addEventListener("pointerdown", handleDocumentPointerDown);
    document.addEventListener("keydown", handleDocumentKeydown);

    unlistenDownload = await ipcListen("download:progress", (event: any) => {
      const data = event.payload as {
        filename: string;
        downloaded: number;
        total: number;
        done: boolean;
      };
      // Only update entries we initiated. Ignore bleed-through from other
      // download:progress emitters (setup wizard, ControlNet, etc.).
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

    // Probe NVIDIA compute capability so we can gate FP8-only recommended
    // entries. Cheap (single nvidia-smi shell-out) and fire-and-forget — a
    // failure just leaves the gate closed, which is the safe default.
    try {
      computeCapability = await getComputeCapability();
      console.debug("[ModelSelector] detected compute capability:", computeCapability);
    } catch (err) {
      console.warn("[ModelSelector] getComputeCapability failed:", err);
      computeCapability = null;
    }
  });

  onDestroy(() => {
    document.removeEventListener("pointerdown", handleDocumentPointerDown);
    document.removeEventListener("keydown", handleDocumentKeydown);
    unlistenDownload?.();
  });

  const activeLoraCount = $derived(
    generation.loras.filter((l) => l.enabled && l.name).length
  );

  // One slider for both LoRA strengths (the default) or separate model and
  // CLIP sliders. A display preference, so it is kept per device rather than
  // per generation tab.
  const LORA_LINKED_KEY = "mooshieui.generation.loraLinkedStrength.v1";
  let loraLinkedStrength = $state(readLoraLinked());
  function readLoraLinked(): boolean {
    try { return localStorage.getItem(LORA_LINKED_KEY) !== "false"; } catch { return true; }
  }
  $effect(() => {
    const linked = String(loraLinkedStrength);
    try { localStorage.setItem(LORA_LINKED_KEY, linked); } catch {}
  });

  function setLoraStrength(set: (v: number) => void, value: number) {
    set(Math.round(value * 100) / 100);
    generation.saveSettings();
  }

  const LORAS_COLLAPSE_KEY = "mooshieui.generation.lorasCollapsed.v1";
  let lorasOpen = $state(localStorage.getItem(LORAS_COLLAPSE_KEY) !== "true");
  let lorasSaveTimer: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const collapsed = String(!lorasOpen);
    if (lorasSaveTimer) clearTimeout(lorasSaveTimer);
    lorasSaveTimer = setTimeout(() => {
      try { localStorage.setItem(LORAS_COLLAPSE_KEY, collapsed); } catch {}
    }, 300);
  });

  function filteredLorasForIndex(index: number) {
    const search = loraSearches[index] ?? "";
    const available = models.imageLorasFor(generation.modelFamily);
    // MiniMax H3 video LoRAs live in the video panel's own stack.
    return filterLoraAutocomplete(
      available,
      search,
      modelCategories.categories,
      modelCategories.assignments,
      [],
      available.length || 1,
    );
  }

  function selectLora(index: number, name: string) {
    generation.setLoraName(index, name);
    generation.saveSettings();
    showLoraDropdown = null;
    loraSearches = { ...loraSearches, [index]: "" };
  }

  function isLoraSelected(index: number, name: string): boolean {
    return generation.loras[index]?.name === name;
  }

  function displayLoraName(fullPath: string): string {
    if (!fullPath) return locale.t('generation.model.select_lora');
    const parts = fullPath.replace(/\\/g, "/").split("/");
    return parts[parts.length - 1];
  }

  /** Get the correct model list for a given category */
  function modelListForCategory(category: string): string[] {
    switch (category) {
      case "checkpoints": return models.checkpoints;
      case "vae": return models.vaes;
      case "loras": return models.loras;
      case "diffusion_models": return models.diffusionModels;
      case "text_encoders": return models.textEncoders;
      case "controlnet": return models.controlnetModels;
      case "upscale_models": return models.upscaleModels;
      default: return [];
    }
  }

  /** Check if ALL components of a recommended model are installed */
  function isRecommendedInstalled(rec: RecommendedModel): boolean {
    if (rec.splitModel) {
      const sm = rec.splitModel;
      return (
        isModelFileInstalled(sm.diffusionModel, models.diffusionModels) &&
        isModelFileInstalled(sm.clipModel, models.textEncoders) &&
        isModelFileInstalled(sm.vaeModel, models.vaes)
      );
    }
    if (rec.checkpoint) {
      if (!isModelFileInstalled(rec.checkpoint, models.checkpoints)) return false;
      if (rec.vaeModel && !isModelFileInstalled(rec.vaeModel, models.vaes)) return false;
      return true;
    }
    return false;
  }

  /** Set of filenames belonging to recommended models — rebuilt only when hash resolution changes */
  const recommendedFilenames = $derived(() => {
    return new Set(
      recommendedModels
        .filter((r) => r.checkpoint)
        .flatMap((r) => {
          const names = [r.checkpoint!.filename];
          if (r.checkpoint!.hash) {
            const resolved = hashResolved[`${r.checkpoint!.category}::${r.checkpoint!.hash}`];
            if (resolved) names.push(resolved);
          }
          return names;
        })
    );
  });

  /** Diffusion/UNET files already covered by a curated recommended entry */
  const recommendedDiffusionFilenames = $derived(() => {
    return new Set(
      recommendedModels
        .filter((r) => r.splitModel)
        .flatMap((r) => {
          const f = r.splitModel!.diffusionModel;
          const names = [f.filename];
          if (f.hash) {
            const resolved = hashResolved[`${f.category}::${f.hash}`];
            if (resolved) names.push(resolved);
          }
          return names;
        })
    );
  });

  const recByLabel = $derived(
    new Map(recommendedModels.map((rec) => [rec.label, rec])),
  );

  function matchesRecommendedModel(rec: RecommendedModel): boolean {
    if (rec.splitModel) {
      if (!generation.useSplitModel || !generation.diffusionModel) return false;
      const expected = rec.splitModel.diffusionModel.filename;
      const resolved = resolvedFilename(rec.splitModel.diffusionModel);
      return generation.diffusionModel === expected || generation.diffusionModel === resolved;
    }
    if (rec.checkpoint) {
      if (generation.useSplitModel || !generation.checkpoint) return false;
      const expected = rec.checkpoint.filename;
      const resolved = resolvedFilename(rec.checkpoint);
      return generation.checkpoint === expected || generation.checkpoint === resolved;
    }
    return false;
  }

  const selectedPickerKey = $derived.by((): string | null => {
    if (generation.isNovelAi && generation.checkpoint) {
      return `novelai:${generation.checkpoint}`;
    }
    if (generation.isComfyPartner && generation.checkpoint) {
      return `comfy:${generation.checkpoint}`;
    }
    if (generation.useSplitModel && generation.diffusionModel) {
      const match = recommendedModels.find((r) => r.splitModel && matchesRecommendedModel(r));
      return match ? `rec:${match.label}` : `diff:${generation.diffusionModel}`;
    }
    const recMatch = recommendedModels.find((r) => r.checkpoint && matchesRecommendedModel(r));
    if (recMatch) return `rec:${recMatch.label}`;
    return generation.checkpoint ? `ckpt:${generation.checkpoint}` : null;
  });

  const pickerEntries = $derived.by((): ModelPickerEntry[] => {
    const items: ModelPickerEntry[] = [];

    if (novelai.apiKeyConfigured || generation.isNovelAi) {
      for (const m of NOVELAI_MODELS) {
        items.push({
          key: `novelai:${m.id}`,
          source: "novelai",
          kind: "novelai",
          label: m.label,
          value: m.id,
          adult: m.adult,
          installed: true,
        });
      }
    }

    if (comfyCredits.eligible || generation.isComfyPartner) {
      const gpuSecLabel = locale.t("generation.video.comfy_cost_gpu_sec");
      for (const m of COMFY_PARTNER_IMAGE_MODELS) {
        items.push({
          key: `comfy:${m.id}`,
          source: "comfy",
          kind: "comfy_partner",
          label: m.label,
          value: m.id,
          beta: m.beta,
          supportsEdit: m.supportsEdit,
          costLabel: formatPartnerEntryCost(m, gpuSecLabel),
          installed: true,
        });
      }
    }

    for (const rec of recommendedModels) {
      const installed = isRecommendedInstalled(rec);
      const localOnly = !installed && recommendedLocalOnly(rec);
      if (rec.minComputeCapability !== undefined && !installed) {
        if (computeCapability === null || computeCapability < rec.minComputeCapability) continue;
      }
      if (rec.detectionOnly && !installed && !localOnly && !detectedLocally(rec)) continue;
      const recCategoryKind = rec.splitModel ? "diffusion" : rec.checkpoint ? "checkpoint" : undefined;
      const recCategoryFilename = installed
        ? rec.splitModel
          ? resolvedFilename(rec.splitModel.diffusionModel)
          : rec.checkpoint
            ? resolvedFilename(rec.checkpoint)
            : undefined
        : undefined;
      items.push({
        key: `rec:${rec.label}`,
        source: installed ? "local" : "download",
        kind: "recommended",
        label: rec.label,
        value: rec.label,
        installed,
        localOnly,
        size: rec.sizeKey ? locale.t(rec.sizeKey) : rec.size,
        gateHint: rec.gateHint,
        noticeKey: rec.noticeKey,
        isDiffusion: Boolean(rec.splitModel),
        isCurated: true,
        categoryKind: recCategoryKind,
        categoryFilename: recCategoryFilename,
      });
    }

    const excluded = recommendedFilenames();
    for (const ckpt of models.checkpoints) {
      if (excluded.has(ckpt)) continue;
      const { name, folder } = splitModelPath(ckpt);
      items.push({
        key: `ckpt:${ckpt}`,
        source: "local",
        kind: "checkpoint",
        label: name,
        folder,
        value: ckpt,
        installed: true,
        categoryKind: "checkpoint",
        categoryFilename: ckpt,
      });
    }

    const excludedDiffusion = recommendedDiffusionFilenames();
    for (const dm of models.diffusionModels) {
      if (excludedDiffusion.has(dm)) continue;
      const { name, folder } = splitModelPath(dm);
      items.push({
        key: `diff:${dm}`,
        source: "local",
        kind: "diffusion",
        label: name,
        folder,
        value: dm,
        installed: true,
        isDiffusion: true,
        categoryKind: "diffusion",
        categoryFilename: dm,
      });
    }

    return items;
  });

  function openModelPicker() {
    showLoraDropdown = null;
    showArchitecturePicker = false;
    showModelPicker = true;
  }

  function closeModelPicker() {
    showModelPicker = false;
  }

  async function openLoraDropdown(index: number) {
    showModelPicker = false;
    showLoraDropdown = index;
    await tick();
    const container = activeLoraDropdownListEl;
    const selectedRow = container?.querySelector<HTMLElement>('[data-selected="true"]');
    if (!container || !selectedRow) return;

    const containerRect = container.getBoundingClientRect();
    const rowRect = selectedRow.getBoundingClientRect();
    const rowTop = rowRect.top - containerRect.top + container.scrollTop;
    container.scrollTop = Math.max(0, rowTop - 8);
  }
  function toggleLoraDropdown(index: number) {
    if (showLoraDropdown === index) {
      showLoraDropdown = null;
      return;
    }
    void openLoraDropdown(index);
  }

  /**
   * Pick a NovelAI model.
   *
   * Deliberately not routed through `selectCheckpoint`: there is no file on
   * disk, so the metadata detection and hashing it kicks off have nothing to
   * work on. The store clears the local-model state and applies NovelAI's own
   * recommended sampling settings instead.
   */
  function selectNovelAiModel(id: string) {
    downloadError = "";
    generation.selectNovelAiModel(id);
    closeModelPicker();
  }

  function selectComfyPartnerModel(id: string) {
    downloadError = "";
    generation.selectComfyPartnerModel(id);
    closeModelPicker();
  }

  function selectCheckpoint(name: string) {
    downloadError = "";
    // Clear split model state when selecting a normal checkpoint. Detection may
    // flip this back (and re-set modelSourceCategory) if the file turns out to be
    // a split-file model that just happens to live in checkpoints/.
    generation.useSplitModel = false;
    generation.diffusionModel = null;
    generation.modelSourceCategory = null;
    generation.clipModel = null;
    generation.clipType = null;
    // generation.vae = "";  // Reset selected vae for checkpoint
    generation.checkpoint = name;
    generation.applyModelMetadata({
      modelspecPredictionType: null,
      modelspecPredictKey: null,
      modelspecHeaderVPred: false,
      modelFamily: "unknown",
      modelIsSdxlLike: false,
      modelTurboVariant: "none",
      modelRecommendedVae: null,
      modelRecommendedClipModel: null,
      modelRecommendedClipType: null,
    });
    generation.applyModelSpecificPreset();
    closeModelPicker();
  }

  /** Use a diffusion model file discovered on disk (not in the curated recommended list). */
  async function selectCustomDiffusion(filename: string) {
    downloadError = "";
    closeModelPicker();
    generation.useSplitModel = true;
    generation.diffusionModel = filename;
    generation.checkpoint = filename;
    generation.modelSourceCategory = null;
    await generation.fetchAndApplyModelMetadata("diffusion_models", filename);
    generation.applyModelSpecificPreset();
  }

  async function selectRecommended(rec: RecommendedModel) {
    downloadError = "";
    closeModelPicker();

    // Without ComfyUI's list every file reads as missing, and downloading now
    // would fetch gigabytes that are most likely already on disk.
    if (waitingForComfyUi) {
      downloadError = locale.t("generation.model.waiting_comfyui_download");
      return;
    }

    // Check each component individually and download only what's missing
    const missingFiles: { file: ModelFile; label: string }[] = [];
    if (rec.splitModel) {
      const sm = rec.splitModel;
      if (!isModelFileInstalled(sm.diffusionModel, modelListForCategory(sm.diffusionModel.category)))
        missingFiles.push({ file: sm.diffusionModel, label: locale.t('generation.model.downloading_diffusion') });
      if (!isModelFileInstalled(sm.clipModel, modelListForCategory(sm.clipModel.category)))
        missingFiles.push({ file: sm.clipModel, label: locale.t('generation.model.downloading_text_encoder') });
      if (!isModelFileInstalled(sm.vaeModel, modelListForCategory(sm.vaeModel.category)))
        missingFiles.push({ file: sm.vaeModel, label: locale.t('generation.model.downloading_vae') });
    } else if (rec.checkpoint) {
      if (!isModelFileInstalled(rec.checkpoint, modelListForCategory(rec.checkpoint.category)))
        missingFiles.push({ file: rec.checkpoint, label: locale.t('generation.model.downloading_checkpoint') });
      if (rec.vaeModel && !isModelFileInstalled(rec.vaeModel, modelListForCategory(rec.vaeModel.category)))
        missingFiles.push({ file: rec.vaeModel, label: locale.t('generation.model.downloading_vae') });
    }

    if (missingFiles.length > 0 && (models.remote || missingFiles.some(({ file }) => isLocalOnly(file)))) {
      downloadError = unavailableMessage(missingFiles.filter(({ file }) => models.remote || isLocalOnly(file)).map(({ file }) => file));
      return;
    }

    if (missingFiles.length > 0) {
      // Detection-only entries have no download URLs — surface a clear error
      // rather than letting the empty URL hit the backend.
      const undownloadable = missingFiles.filter((m) => !m.file.url);
      if (undownloadable.length > 0) {
        downloadError = `Missing local file(s): ${undownloadable.map((m) => m.file.filename).join(", ")}`;
        downloading = rec.label;
        setTimeout(() => {
          downloading = null;
          downloadError = "";
        }, 4000);
        return;
      }
      downloading = rec.label;
      downloadError = "";
      // Seed a progress row for every file up-front so all three bars are
      // visible from the moment the download starts — even before their first
      // progress event arrives.
      const seeded: Record<string, DlEntry> = {};
      const order: string[] = [];
      for (const { file, label } of missingFiles) {
        seeded[file.filename] = {
          filename: file.filename,
          label,
          downloaded: 0,
          total: 0,
          done: false,
        };
        order.push(file.filename);
      }
      dlEntries = seeded;
      dlOrder = order;

      try {
        // Run all downloads in parallel. Each call emits its own
        // download:progress events keyed by filename, so the UI tracks them
        // independently.
        await Promise.all(
          missingFiles.map(async ({ file }) => {
            await downloadModel(file.url, file.category, file.filename);
            await cacheHashAfterDownload(file);
          }),
        );
        await models.refresh();
      } catch (e) {
        console.error("Failed to download model:", e);
        downloadError = `Download failed: ${e}`;
        setTimeout(() => {
          downloading = null;
          downloadError = "";
          dlEntries = {};
          dlOrder = [];
        }, 3000);
        return;
      } finally {
        if (!downloadError) {
          downloading = null;
          dlEntries = {};
          dlOrder = [];
        }
      }
    }

    const unavailable = recommendedFiles(rec).filter((file) => !isModelFileInstalled(file, modelListForCategory(file.category)));
    if (unavailable.length > 0) {
      downloadError = unavailableMessage(unavailable);
      return;
    }

    // Use resolved filenames (handles renamed files detected by hash). Curated
    // entries always download into the canonical folder, so no source-category
    // override applies.
    generation.modelSourceCategory = null;
    if (rec.splitModel) {
      const sm = rec.splitModel;
      generation.useSplitModel = true;
      generation.diffusionModel = resolvedFilename(sm.diffusionModel);
      generation.clipModel = resolvedFilename(sm.clipModel);
      generation.clipType = sm.clipModel.clipType;
      generation.vae = resolvedFilename(sm.vaeModel);
      generation.checkpoint = rec.label;

      // For detection-only entries we never went through the download path,
      // so cache hashes the first time the user activates the entry. This
      // makes future detections survive renames / directory moves without
      // requiring the user to relink.
      if (rec.detectionOnly) {
        // Fire-and-forget — hashing GBs of weights can take a while.
        void Promise.all([
          cacheHashAfterDownload({ ...sm.diffusionModel, filename: generation.diffusionModel! }),
          cacheHashAfterDownload({ ...sm.clipModel, filename: generation.clipModel! }),
          cacheHashAfterDownload({ ...sm.vaeModel, filename: generation.vae }),
        ]).catch((e) => console.warn("[ModelSelector] hash caching failed:", e));
      }
    } else if (rec.checkpoint) {
      generation.useSplitModel = false;
      generation.diffusionModel = null;
      generation.clipModel = null;
      generation.clipType = null;
      generation.checkpoint = resolvedFilename(rec.checkpoint);
      generation.vae = rec.vaeModel ? resolvedFilename(rec.vaeModel) : "";
    }

    // Apply auto-settings
    if (rec.autoSettings) {
      if (rec.autoSettings.steps !== undefined) generation.steps = rec.autoSettings.steps;
      if (rec.autoSettings.cfg !== undefined) generation.cfg = rec.autoSettings.cfg;
      if (rec.autoSettings.samplerName !== undefined) generation.samplerName = rec.autoSettings.samplerName;
      if (rec.autoSettings.scheduler !== undefined) generation.scheduler = rec.autoSettings.scheduler;
      if (rec.autoSettings.upscaleSteps !== undefined) generation.upscaleSteps = rec.autoSettings.upscaleSteps;
      if (rec.autoSettings.upscaleDenoise !== undefined) generation.upscaleDenoise = rec.autoSettings.upscaleDenoise;
      if (rec.autoSettings.facefixSteps !== undefined) generation.facefixSteps = rec.autoSettings.facefixSteps;
      // Still notify autocomplete about model change (applyModelSpecificPreset won't run)
      autocomplete.notifyModelChanged(generation.isAnima);
    } else {
      generation.applyModelSpecificPreset();
    }
  }

  /** Display name for the current model */
  const displayCheckpoint = $derived(() => {
    if (generation.novelAiModel) return generation.novelAiModel.label;
    if (generation.comfyPartnerModel) return generation.comfyPartnerModel.label;
    if (generation.useSplitModel && generation.diffusionModel) {
      const match = recommendedModels.find((r) => r.splitModel && matchesRecommendedModel(r));
      return match?.label ?? generation.diffusionModel;
    }
    // Check if current checkpoint matches a recommended model (by filename or hash-resolved name)
    const recMatch = recommendedModels.find((r) => r.checkpoint && matchesRecommendedModel(r));
    if (recMatch) return recMatch.label;
    return generation.checkpoint || locale.t('generation.model.select_checkpoint');
  });

  function handleSelectPickerEntry(entry: ModelPickerEntry) {
    recordRecentSelection(entry.key);
    if (entry.kind === "novelai") {
      selectNovelAiModel(entry.value);
      return;
    }
    if (entry.kind === "comfy_partner") {
      selectComfyPartnerModel(entry.value);
      return;
    }
    if (entry.kind === "recommended") {
      const rec = recByLabel.get(entry.value);
      if (rec) void selectRecommended(rec);
      return;
    }
    if (entry.kind === "diffusion") {
      void selectCustomDiffusion(entry.value);
      return;
    }
    selectCheckpoint(entry.value);
  }
</script>

{#snippet loraStrengthRow(label: string, tip: string, value: number, set: (v: number) => void)}
  <div use:scrollCapture>
    <div class="flex items-center justify-between text-xs mb-0.5">
      <span class="text-neutral-500">{label}<InfoTip text={tip} /></span>
      <EditableValue
        {value}
        min={LORA_STRENGTH_MIN}
        max={LORA_STRENGTH_MAX}
        step={0.01}
        decimals={2}
        onchange={(v) => setLoraStrength(set, v)}
      />
    </div>
    <input
      type="range"
      {value}
      oninput={(e) => setLoraStrength(set, Number((e.currentTarget as HTMLInputElement).value))}
      ondblclick={() => setLoraStrength(set, 1)}
      min={Math.min(LORA_SLIDER_MIN, Math.floor(value))}
      max={Math.max(LORA_SLIDER_MAX, Math.ceil(value))}
      step={LORA_SLIDER_STEP}
      title={locale.t('generation.model.lora_strength_reset')}
      class="w-full accent-indigo-500"
    />
  </div>
{/snippet}

{#snippet adultPill()}
  <span class="shrink-0 rounded-full border border-rose-500/40 bg-rose-500/10 px-1.5 py-0.5 text-[9px] font-semibold leading-none text-rose-300">{locale.t('generation.model.adult_badge')}</span>
{/snippet}

<div bind:this={modelSelectorRootEl} class="space-y-3">
  <!-- Checkpoint -->
  <div class="relative">
    <div class="mb-1 flex items-center justify-between gap-2">
      <label class="block text-xs text-neutral-400">{locale.t('generation.model.checkpoint')}<InfoTip text={locale.t('generation.model.checkpoint_tip')} /></label>
      <!-- NovelAI models are remote, so there is no file to detect an architecture from. -->
      {#if generation.currentModelMetadataKey() && !generation.isNovelAi && !generation.isComfyPartner}
        <div bind:this={architecturePickerEl} class="relative shrink-0">
          <button
            type="button"
            class="shrink-0 text-[11px] font-medium transition-colors cursor-pointer {generation.isModelMetadataLoading
              ? 'text-amber-300 hover:text-amber-200'
              : currentFamilyOverride()
                ? 'text-indigo-400 hover:text-indigo-300'
                : generation.modelFamily === 'unknown'
                  ? 'text-red-400 hover:text-red-300'
                  : 'text-neutral-400 hover:text-neutral-200'}"
            title={locale.t("generation.model.architecture_picker_title")}
            onclick={() => showArchitecturePicker = !showArchitecturePicker}
          >
            {architectureBadgeLabel()}
          </button>
          {#if showArchitecturePicker}
            <div class="absolute right-0 top-[calc(100%+6px)] z-20 min-w-40 rounded-lg border border-neutral-700 bg-neutral-900 p-2 shadow-xl">
              <button
                type="button"
                class="mb-1 w-full rounded px-2 py-1 text-left text-xs text-neutral-300 hover:bg-neutral-800"
                onclick={() => applyCurrentModelFamilyOverride(null)}
              >
                {locale.t("generation.model.architecture_auto")}
              </button>
              {#each allModelFamilies().filter((family) => family !== "unknown") as family}
                <button
                  type="button"
                  class="block w-full rounded px-2 py-1 text-left text-xs text-neutral-300 hover:bg-neutral-800"
                  onclick={() => applyCurrentModelFamilyOverride(family)}
                >
                  {family}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </div>
    <button
      class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-left text-neutral-100 hover:border-neutral-600 focus:outline-none focus:border-indigo-500 transition-colors flex items-center gap-2 cursor-pointer"
      onclick={openModelPicker}
      disabled={downloading !== null}
    >
      <span class="min-w-0 flex-1 truncate">{displayCheckpoint()}</span>
      {#if generation.novelAiModel?.adult}
        {@render adultPill()}
      {/if}
      {#if generation.isNovelAi}
        <span class="shrink-0 text-[10px] uppercase tracking-wide text-neutral-400">
          {locale.t("generation.model.cloud_badge")}
        </span>
      {:else if generation.isComfyPartner}
        <span class="shrink-0 text-[10px] uppercase tracking-wide text-neutral-400">
          {locale.t("generation.comfy_partner.badge")}
        </span>
      {/if}
      <svg
        xmlns="http://www.w3.org/2000/svg"
        class="h-3.5 w-3.5 shrink-0 text-neutral-400"
        viewBox="0 0 20 20"
        fill="currentColor"
        aria-hidden="true"
      >
        <path
          fill-rule="evenodd"
          d="M5.23 7.21a.75.75 0 011.06.02L10 11.168l3.71-3.938a.75.75 0 111.08 1.04l-4.25 4.5a.75.75 0 01-1.08 0l-4.25-4.5a.75.75 0 01.02-1.06z"
          clip-rule="evenodd"
        />
      </svg>
    </button>
    {#if waitingForComfyUi && !generation.isNovelAi && !generation.isComfyPartner}
      <p class="mt-2 text-[11px] text-neutral-400">{locale.t("generation.model.waiting_comfyui")}</p>
    {/if}
    {#if unavailableSelection.length > 0}
      <p class="mt-2 text-[11px] text-amber-300">{locale.t("generation.model.unavailable_server")}: {unavailableSelection.join(", ")}</p>
    {/if}
    {#if !generation.isNovelAi && !generation.isComfyPartner && generation.wrongKindMessage("model")}
      <p role="alert" class="mt-2 rounded-lg border border-red-600/30 bg-red-600/10 px-3 py-2 text-[11px] text-red-300">
        {generation.wrongKindMessage("model")}
      </p>
    {/if}
    {#if showMisplacedModelAlert}
      <div role="alert" class="mt-2 rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-200 space-y-1.5">
        <div class="flex items-start justify-between gap-2">
          <span class="leading-snug">
            {locale.t("generation.model.misplaced_warning", { family: generation.modelFamily })}
          </span>
          <button
            type="button"
            onclick={dismissMisplacedAlert}
            class="shrink-0 text-amber-300/70 hover:text-amber-100 leading-none text-sm px-0.5 cursor-pointer"
            title={locale.t("common.close")}
            aria-label={locale.t("common.close")}
          >
            &times;
          </button>
        </div>
        {#if !models.remote}
          <div class="flex items-center gap-2">
            <button
              type="button"
              onclick={moveMisplacedCheckpointToDiffusionModels}
              disabled={movingMisplacedModel}
              class="rounded-md bg-amber-500/20 hover:bg-amber-500/30 border border-amber-500/40 px-2.5 py-1 text-[11px] font-medium text-amber-100 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
            >
              {movingMisplacedModel
                ? locale.t("generation.model.moving_to_diffusion")
                : locale.t("generation.model.move_to_diffusion")}
            </button>
          </div>
        {/if}
        {#if moveMisplacedError}
          <p class="text-[10px] text-red-300 break-words">{moveMisplacedError}</p>
        {/if}
      </div>
    {/if}
    {#if downloadError}
      <p role="alert" class="mt-2 text-[11px] text-amber-300">{downloadError}</p>
    {/if}
    {#if models.remote}
      <p class="mt-2 text-[11px] text-neutral-400">{locale.t("generation.model.external_download_hint")}</p>
    {/if}
    {#if downloading}
      <div class="mt-2 bg-neutral-800/80 rounded-lg px-3 py-2 space-y-2">
        {#each dlOrder as filename (filename)}
          {@const entry = dlEntries[filename]}
          {#if entry}
            <div>
              <div class="flex items-center justify-between text-[11px] text-neutral-400 mb-1">
                <span class="truncate mr-2 flex items-center gap-1.5">
                  {#if entry.done}
                    <svg class="w-3 h-3 text-emerald-400 shrink-0" viewBox="0 0 20 20" fill="currentColor" aria-hidden="true">
                      <path fill-rule="evenodd" d="M16.704 5.29a1 1 0 010 1.42l-7.5 7.5a1 1 0 01-1.42 0l-3.5-3.5a1 1 0 111.42-1.42L8.5 12.08l6.79-6.79a1 1 0 011.414 0z" clip-rule="evenodd" />
                    </svg>
                  {/if}
                  <span class="truncate">{entry.label}</span>
                </span>
                {#if entry.total > 0}
                  <span class="shrink-0 tabular-nums">
                    {locale.formatBytes(entry.downloaded)} / {locale.formatBytes(entry.total)} ({dlPercent(entry)}%)
                  </span>
                {/if}
              </div>
              {#if entry.total > 0}
                <div class="w-full bg-neutral-700 rounded-full h-1.5 overflow-hidden">
                  <div
                    class="h-full rounded-full transition-[width] duration-300 ease-out {entry.done ? 'bg-emerald-400' : 'bg-indigo-400'}"
                    style="width: {dlPercent(entry)}%"
                  ></div>
                </div>
              {:else}
                <div class="w-full bg-neutral-700 rounded-full h-1.5 overflow-hidden">
                  <div class="bg-indigo-400 h-full rounded-full w-1/3 animate-pulse"></div>
                </div>
              {/if}
            </div>
          {/if}
        {/each}
      </div>
    {/if}
    {#if wanSplitVariant === "a14bHigh"}
      {#if wanPairedLowNoise}
        <div class="mt-2 rounded-lg border border-neutral-700 bg-neutral-800/60 px-3 py-2 text-[11px] text-neutral-300">
          {locale.t('generation.model.wan_low_noise_paired', { file: wanPairedLowNoise.split(/[\\/]/).pop() ?? wanPairedLowNoise })}
        </div>
      {:else}
        <div class="mt-2 rounded-lg border border-amber-600/30 bg-amber-600/10 px-3 py-2 text-[11px] text-amber-300">
          {locale.t('generation.model.wan_low_noise_missing')}
        </div>
      {/if}
    {:else if wanSplitVariant === "notTextToImage"}
      <div class="mt-2 rounded-lg border border-amber-600/30 bg-amber-600/10 px-3 py-2 text-[11px] text-amber-300">
        {locale.t('generation.model.wan_not_text_to_image')}
      </div>
    {/if}
    {#if showNvfp4Warning}
      <div class="mt-2 rounded-lg border border-amber-600/30 bg-amber-600/10 px-3 py-2 text-[11px] text-amber-300">
        {locale.t('generation.model.nvfp4_warning')}
      </div>
    {/if}
    {#if showModelPicker}
      <ModelPickerModal
        entries={pickerEntries}
        selectedKey={selectedPickerKey}
        pinnedKeys={pinnedModelKeys}
        recentKeys={recentModelKeys}
        comfyBalanceUsd={comfyCredits.eligible ? (comfyCredits.status?.effective_balance_usd ?? 0) : null}
        {waitingForComfyUi}
        remoteServer={models.remote}
        onselect={handleSelectPickerEntry}
        ontogglepin={handleToggleModelPin}
        onclose={closeModelPicker}
      />
    {/if}

    <!-- ModelSpec info -->
    {#if modelSpecUnavailable && !modelSpec}
      <div class="mt-1.5 text-[11px] text-neutral-600">{locale.t('generation.model.no_modelspec')}</div>
    {:else if modelSpec}
      <button
        class="mt-1.5 w-full flex items-center gap-1.5 text-[11px] text-neutral-400 hover:text-neutral-200 transition-colors"
        onclick={() => (showModelInfo = !showModelInfo)}
      >
        <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 20 20" fill="currentColor"><path fill-rule="evenodd" d="M18 10a8 8 0 11-16 0 8 8 0 0116 0zm-7-4a1 1 0 11-2 0 1 1 0 012 0zM9 9a1 1 0 000 2v3a1 1 0 001 1h1a1 1 0 100-2v-3a1 1 0 00-1-1H9z" clip-rule="evenodd"/></svg>
        {showModelInfo ? locale.t('generation.model.hide_model_info') : locale.t('generation.model.show_model_info')}
        {#if modelSpec.title}
          <span class="text-neutral-500 truncate">— {modelSpec.title}</span>
        {/if}
        <span class="ml-auto text-[10px] text-neutral-500">{locale.t("generation.model_spec_badge")}</span>
      </button>
      {#if showModelInfo}
        <div class="mt-1.5 bg-neutral-800/60 border border-neutral-700/50 rounded-lg p-2.5 space-y-1.5 text-xs">
          {#if modelSpecThumbnail}
            <img
              src={modelSpecThumbnail}
              alt={locale.t('generation.model.thumbnail_alt')}
              class="w-full max-h-48 object-contain rounded-md bg-neutral-900/60"
            />
          {/if}
          {#if modelSpec.title}
            <div class="font-medium text-neutral-200">{modelSpec.title}</div>
          {/if}
          {#if modelSpec.author}
            <div class="text-neutral-500">by {modelSpec.author}</div>
          {/if}
          {#if modelSpec.date}
            <div class="flex gap-2">
              <span class="text-neutral-500">{locale.t('generation.model.date_label')}</span>
              <span class="text-neutral-300">{modelSpec.date}</span>
            </div>
          {/if}
          {#if modelSpec.description}
            <div class="text-neutral-400 text-[11px] whitespace-pre-line max-h-32 overflow-y-auto">{stripHtml(modelSpec.description)}</div>
          {/if}
          {#if modelSpec.architecture}
            <div class="flex gap-2">
              <span class="text-neutral-500">{locale.t('generation.model.architecture_label')}</span>
              <span class="text-neutral-300">
                {modelSpec.architecture}
                {#if modelSpec.architecture_inferred === "true"}
                  <span class="text-neutral-500">({locale.t('generation.model.architecture_inferred')})</span>
                {/if}
              </span>
            </div>
          {/if}
          {#if modelSpec.implementation}
            <div class="flex gap-2">
              <span class="text-neutral-500 shrink-0">{locale.t('generation.model.implementation_label')}</span>
              <span class="text-neutral-300 break-all">{modelSpec.implementation}</span>
            </div>
          {/if}
          {#if modelSpec.hash}
            <div class="flex gap-2 items-center">
              <span class="text-neutral-500">{locale.t('generation.model.hash_label')}</span>
              <span class="text-neutral-300 font-mono text-[10px]">{modelSpec.hash}</span>
              <button
                class="text-neutral-500 hover:text-neutral-300 transition-colors"
                title={locale.t('generation.model.copy_hash')}
                onclick={() => { if (modelSpec?.hash) navigator.clipboard.writeText(modelSpec.hash); }}
              >
                <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 20 20" fill="currentColor"><path d="M8 2a1 1 0 000 2h2a1 1 0 100-2H8z"/><path d="M3 5a2 2 0 012-2 3 3 0 003 3h2a3 3 0 003-3 2 2 0 012 2v6h-4.586l1.293-1.293a1 1 0 00-1.414-1.414l-3 3a1 1 0 000 1.414l3 3a1 1 0 001.414-1.414L10.414 13H15v3a2 2 0 01-2 2H5a2 2 0 01-2-2V5z"/></svg>
              </button>
            </div>
          {/if}
          {#if modelSpec.hash_sha256}
            <div class="flex gap-2 items-center">
              <span class="text-neutral-500 shrink-0">{locale.t('generation.model.hash_sha256_label')}</span>
              <span class="text-neutral-300 font-mono text-[10px] truncate">{modelSpec.hash_sha256}</span>
              <button
                class="text-neutral-500 hover:text-neutral-300 transition-colors shrink-0"
                title={locale.t('generation.model.copy_hash')}
                onclick={() => { if (modelSpec?.hash_sha256) navigator.clipboard.writeText(modelSpec.hash_sha256); }}
              >
                <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3" viewBox="0 0 20 20" fill="currentColor"><path d="M8 2a1 1 0 000 2h2a1 1 0 100-2H8z"/><path d="M3 5a2 2 0 012-2 3 3 0 003 3h2a3 3 0 003-3 2 2 0 012 2v6h-4.586l1.293-1.293a1 1 0 00-1.414-1.414l-3 3a1 1 0 000 1.414l3 3a1 1 0 001.414-1.414L10.414 13H15v3a2 2 0 01-2 2H5a2 2 0 01-2-2V5z"/></svg>
              </button>
            </div>
          {/if}
          {#if modelSpec.resolution}
            <div class="flex gap-2">
              <span class="text-neutral-500">{locale.t('generation.model.resolution_label')}</span>
              <span class="text-neutral-300">{modelSpec.resolution}</span>
            </div>
          {/if}
          {#if modelSpec.prediction_type}
            <div class="flex gap-2">
              <span class="text-neutral-500">{locale.t('generation.model.prediction_label')}</span>
              <span class="text-neutral-300">{modelSpec.prediction_type}</span>
            </div>
          {/if}
          {#if modelSpec.trigger_phrase}
            <div>
              <span class="text-neutral-500">{locale.t('generation.model.trigger_phrase_label')}</span>
              <button
                class="ml-1.5 text-indigo-400 hover:text-indigo-300 transition-colors"
                title={locale.t('generation.model.copy_trigger')}
                onclick={() => {
                  if (modelSpec?.trigger_phrase && !generation.positivePrompt.includes(modelSpec.trigger_phrase)) {
                    generation.positivePrompt = generation.positivePrompt
                      ? `${modelSpec.trigger_phrase}, ${generation.positivePrompt}`
                      : modelSpec.trigger_phrase;
                  }
                }}
              >
                {modelSpec.trigger_phrase}
                <svg xmlns="http://www.w3.org/2000/svg" class="w-3 h-3 inline ml-0.5" viewBox="0 0 20 20" fill="currentColor"><path d="M8 2a1 1 0 000 2h2a1 1 0 100-2H8z"/><path d="M3 5a2 2 0 012-2 3 3 0 003 3h2a3 3 0 003-3 2 2 0 012 2v6h-4.586l1.293-1.293a1 1 0 00-1.414-1.414l-3 3a1 1 0 000 1.414l3 3a1 1 0 001.414-1.414L10.414 13H15v3a2 2 0 01-2 2H5a2 2 0 01-2-2V5z"/></svg>
              </button>
            </div>
          {/if}
          {#if modelSpec.usage_hint}
            <div class="text-neutral-400 text-[11px] italic whitespace-pre-line">{stripHtml(modelSpec.usage_hint)}</div>
          {/if}
          {#if modelSpec.preprocessor}
            <div class="flex gap-2">
              <span class="text-neutral-500 shrink-0">{locale.t('generation.model.preprocessor_label')}</span>
              <span class="text-neutral-300 break-all">{modelSpec.preprocessor}</span>
            </div>
          {/if}
          {#if modelSpec.encoder_layer}
            <div class="flex gap-2">
              <span class="text-neutral-500 shrink-0">{locale.t('generation.model.encoder_layer_label')}</span>
              <span class="text-neutral-300">{modelSpec.encoder_layer}</span>
            </div>
          {/if}
          {#if modelSpec.merged_from}
            <div class="flex gap-2">
              <span class="text-neutral-500 shrink-0">{locale.t('generation.model.merged_from_label')}</span>
              <span class="text-neutral-300 break-words">{modelSpec.merged_from}</span>
            </div>
          {/if}
          {#if modelSpec.tags}
            <div class="flex flex-wrap gap-1 mt-1">
              {#each modelSpec.tags.split(",").map(t => t.trim()).filter(Boolean) as tag}
                <span class="px-1.5 py-0.5 bg-neutral-700/50 text-neutral-400 rounded text-[10px]">{tag}</span>
              {/each}
            </div>
          {/if}
          {#if extraModelSpecFields.length}
            <div class="pt-1.5 border-t border-neutral-700/50 space-y-1">
              <div class="text-neutral-500 text-[10px] uppercase tracking-wide">{locale.t('generation.model.other_fields_label')}</div>
              {#each extraModelSpecFields as entry (entry.field)}
                <div class="flex gap-2 text-[10px]">
                  <span class="text-neutral-600 shrink-0 font-mono">{entry.field}</span>
                  <span class="text-neutral-400 break-all whitespace-pre-line max-h-24 overflow-y-auto">{entry.value}</span>
                </div>
              {/each}
            </div>
          {/if}
          {#if modelSpec.license}
            <div class="flex gap-2 text-[10px]">
              <span class="text-neutral-600">{locale.t('generation.model.license_label')}</span>
              <span class="text-neutral-500">{modelSpec.license}</span>
            </div>
          {/if}
          {#if modelSpec.sai_model_spec}
            <div class="flex gap-2 text-[10px]">
              <span class="text-neutral-600">{locale.t('generation.model.spec_version_label')}</span>
              <span class="text-neutral-500">{modelSpec.sai_model_spec}</span>
            </div>
          {/if}
        </div>
      {/if}
    {/if}
  </div>

  <!-- VAE. NovelAI and Comfy Partner decode on their own servers, so there is nothing to pick. -->
  {#if !generation.isNovelAi && !generation.isComfyPartner}
  <div>
    <label class="block text-xs text-neutral-400 mb-1">{locale.t('generation.model.vae')}<InfoTip text={locale.t('generation.model.vae_tip')} /></label>
    <select
      bind:value={generation.vae}
      class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
    >
      <option value="">{locale.t('generation.model.auto_vae')}</option>
      {#each models.vaes as vae}
        <option value={vae}>{vae}</option>
      {/each}
    </select>
    {#if generation.wrongKindMessage("vae")}
      <p role="alert" class="mt-2 rounded-lg border border-red-600/30 bg-red-600/10 px-3 py-2 text-[11px] text-red-300">
        {generation.wrongKindMessage("vae")}
      </p>
    {/if}
  </div>
  {/if}

  <!-- Text encoder (split models only). Lists files from both the
       text_encoders/ and clip/ folders (models.textEncoders merges them). -->
  {#if generation.useSplitModel}
    <div>
      <label class="block text-xs text-neutral-400 mb-1">{locale.t('generation.model.text_encoder')}<InfoTip text={locale.t('generation.model.text_encoder_tip')} /></label>
      <select
        bind:value={generation.clipModel}
        onchange={() => {
          // A manual Krea 2 pick sets the uncensored preference too, so the
          // auto-selection never swaps it back.
          if (generation.modelFamily === "krea2" && isKrea2Encoder(generation.clipModel)) {
            generation.krea2UncensoredEncoder = isKrea2UncensoredEncoder(generation.clipModel);
          }
          generation.saveSettings();
        }}
        class="w-full bg-neutral-800 border border-neutral-700 rounded-lg px-3 py-2 text-sm text-neutral-100 focus:outline-none focus:border-indigo-500 transition-colors"
      >
        <option value={null}>{locale.t('generation.model.text_encoder_none')}</option>
        {#each models.textEncoders as encoder}
          <option value={encoder}>{encoder}</option>
        {/each}
      </select>
      {#if generation.wrongKindMessage("clip")}
        <p role="alert" class="mt-2 rounded-lg border border-red-600/30 bg-red-600/10 px-3 py-2 text-[11px] text-red-300">
          {generation.wrongKindMessage("clip")}
        </p>
      {/if}
      {#if showKrea2EncoderWarning}
        <div class="mt-2 rounded-lg border border-amber-600/30 bg-amber-600/10 px-3 py-2 text-[11px] text-amber-300">
          {locale.t('generation.model.krea2_encoder_warning')}
        </div>
      {/if}
      {#if showKrea2Uncensored}
        {@const size = locale.formatBytes(krea2UncensoredMissingBytes)}
        <div class="mt-2 rounded-lg border border-neutral-700 bg-neutral-800/60 px-3 py-2 space-y-1.5">
          <div class="flex items-center justify-between gap-2 text-[11px]">
            <span class="text-neutral-300">
              {locale.t('generation.model.krea2_uncensored_title')}
              <InfoTip text={locale.t('generation.model.krea2_uncensored_tip')} />
            </span>
            {#if krea2UncensoredOn && !krea2UncensoredMissing.length}
              <span class="text-emerald-400 shrink-0">{locale.t('generation.model.krea2_uncensored_active')}</span>
            {/if}
          </div>
          {#if krea2UncensoredMissing.length && !models.remote}
            <button
              type="button"
              class="w-full rounded-md bg-indigo-600 px-2 py-1 text-[11px] text-white hover:bg-indigo-500 disabled:opacity-60 disabled:cursor-not-allowed transition-colors"
              disabled={downloading !== null}
              onclick={downloadKrea2Uncensored}
            >
              {#if krea2UncensoredProgress !== null}
                {locale.t('generation.model.krea2_uncensored_downloading', { percent: krea2UncensoredProgress })}
              {:else if krea2UncensoredOn}
                {locale.t('generation.model.krea2_uncensored_finish', { size })}
              {:else}
                {locale.t('generation.model.krea2_uncensored_download', { size })}
              {/if}
            </button>
          {:else if !krea2UncensoredOn && krea2UncensoredInstalled}
            <button
              type="button"
              class="w-full rounded-md bg-indigo-600 px-2 py-1 text-[11px] text-white hover:bg-indigo-500 transition-colors"
              onclick={() => setKrea2Uncensored(true)}
            >
              {locale.t('generation.model.krea2_uncensored_use')}
            </button>
          {/if}
          {#if krea2UncensoredOn}
            <button
              type="button"
              class="w-full rounded-md border border-neutral-600 px-2 py-1 text-[11px] text-neutral-300 hover:border-neutral-500 hover:text-neutral-100 transition-colors"
              onclick={() => setKrea2Uncensored(false)}
            >
              {locale.t('generation.model.krea2_uncensored_use_standard')}
            </button>
          {/if}
        </div>
      {/if}
    </div>

    <!-- INT8-Fast (ConvRot) loader toggle — only relevant for split models that
         are not .gguf (which already route through UnetLoaderGGUF). Follows the
         NAG/APG gating pattern: probe OTUNetLoaderW8A8 availability on connect,
         disable toggle + show install button when missing, never auto-enable. -->
    <div>
      <div class="flex items-center justify-between">
        <label class="flex items-center gap-2 text-xs text-neutral-400 select-none cursor-pointer">
          <input
            type="checkbox"
            class="accent-indigo-500"
            disabled={int8FastAvailable === false || isGgufDiffusionModel}
            checked={generation.int8FastEnabled}
            onchange={(e) => {
              generation.int8FastEnabled = (e.target as HTMLInputElement).checked;
              generation.saveSettings();
            }}
          />
          {locale.t('generation.model.int8_fast_label')}
          <InfoTip text={locale.t('generation.model.int8_fast_tip')} />
        </label>
        {#if isGgufDiffusionModel}
          <span class="text-[10px] text-neutral-500">{locale.t('generation.model.int8_fast_gguf_hint')}</span>
        {:else if int8FastAvailable === false}
          <span class="text-[10px] text-amber-400">{locale.t('generation.model.int8_fast_not_installed')}</span>
        {/if}
      </div>

      {#if int8FastAvailable === false}
        <div class="mt-1.5">
          <button
            class="text-xs text-indigo-400 hover:text-indigo-300 transition-colors disabled:opacity-50"
            disabled={int8FastInstalling}
            onclick={handleInt8FastInstall}
          >
            {int8FastInstalling ? locale.t('generation.model.int8_fast_installing') : locale.t('generation.model.int8_fast_install')}
          </button>
          {#if int8FastInstallError}
            <div class="mt-1 text-[11px] text-red-400">
              {locale.t('generation.model.int8_fast_install_error', { error: int8FastInstallError })}
            </div>
          {/if}
          <div class="mt-1 text-[10px] text-neutral-500">{locale.t('generation.model.int8_fast_nvidia_only')}</div>
        </div>
      {/if}

      {#if generation.int8FastEnabled && int8FastAvailable !== false}
        <div class="mt-2 ml-4">
          <label class="flex items-center gap-2 text-xs text-neutral-400 select-none cursor-pointer">
            <input
              type="checkbox"
              class="accent-indigo-500"
              checked={generation.int8FastConvrot}
              onchange={(e) => {
                generation.int8FastConvrot = (e.target as HTMLInputElement).checked;
                generation.saveSettings();
              }}
            />
            {locale.t('generation.model.int8_fast_convrot_label')}
            <InfoTip text={locale.t('generation.model.int8_fast_convrot_tip')} />
          </label>
        </div>
      {/if}

      {#if showInt8FastHint}
        <div class="mt-1.5 rounded-lg border border-indigo-600/30 bg-indigo-600/10 px-3 py-2 text-[11px] text-indigo-300">
          {locale.t('generation.model.int8_fast_hint')}
        </div>
      {/if}
    </div>
  {/if}

  <!-- LoRAs. Cloud APIs have no LoRA equivalent. -->
  {#if !generation.isNovelAi && !generation.isComfyPartner}
  <div>
    <div class="flex items-center justify-between mb-1.5">
      <div class="flex items-center gap-2">
        <label class="text-xs text-neutral-400">{locale.t('generation.model.lora_title')}<InfoTip text={locale.t('generation.model.lora_tip')} /></label>
        {#if activeLoraCount > 0}
          <span class="text-[10px] tabular-nums text-neutral-500">
            {activeLoraCount} active
          </span>
        {/if}
      </div>
      <div class="flex items-center gap-2">
        {#if generation.loras.length > 0}
          <button
            class="p-0.5 rounded transition-colors {loraLinkedStrength ? 'text-indigo-400 hover:text-indigo-300' : 'text-neutral-500 hover:text-neutral-300'}"
            onclick={() => (loraLinkedStrength = !loraLinkedStrength)}
            role="switch"
            aria-checked={loraLinkedStrength}
            title={locale.t(loraLinkedStrength ? 'generation.model.lora_strength_split' : 'generation.model.lora_strength_link')}
            aria-label={locale.t(loraLinkedStrength ? 'generation.model.lora_strength_split' : 'generation.model.lora_strength_link')}
          >
            {#if loraLinkedStrength}
              <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>
            {:else}
              <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18.84 12.25l1.72-1.71a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M5.17 11.75l-1.71 1.71a5 5 0 0 0 7.07 7.07l1.71-1.71"/><line x1="8" y1="2" x2="8" y2="5"/><line x1="2" y1="8" x2="5" y2="8"/><line x1="16" y1="19" x2="16" y2="22"/><line x1="19" y1="16" x2="22" y2="16"/></svg>
            {/if}
          </button>
        {/if}
        <button
          onclick={() => {
            generation.addLora();
            generation.saveSettings();
          }}
          class="text-xs text-indigo-400 hover:text-indigo-300 transition-colors"
        >
          {locale.t('generation.model.add_lora')}
        </button>
        {#if generation.loras.length > 0}
          <button
            class="text-neutral-400 hover:text-neutral-200 focus:outline-none"
            onclick={() => (lorasOpen = !lorasOpen)}
            title={lorasOpen ? locale.t('common.collapse', { section: locale.t('generation.model.lora_title') }) : locale.t('common.expand', { section: locale.t('generation.model.lora_title') })}
            aria-label={lorasOpen ? locale.t('common.collapse', { section: locale.t('generation.model.lora_title') }) : locale.t('common.expand', { section: locale.t('generation.model.lora_title') })}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="w-3.5 h-3.5 transition-transform {lorasOpen ? '' : '-rotate-90'}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>
          </button>
        {/if}
      </div>
    </div>
    {#if lorasOpen}
    {#each generation.loras as lora, i}
      <div
        class="mb-2 rounded-lg border p-2.5 transition-opacity {lora.enabled
          ? 'bg-neutral-800 border-neutral-700'
          : 'bg-neutral-800/50 border-neutral-700/50 opacity-50'}"
      >
        <!-- Header row: toggle + name + remove -->
        <div class="flex items-center gap-2 mb-2">
          <button
            class="relative w-8 h-4 rounded-full transition-colors shrink-0 {lora.enabled
              ? 'bg-indigo-600'
              : 'bg-neutral-700'}"
            onclick={() => {
              generation.toggleLora(i);
              generation.saveSettings();
            }}
            role="switch"
            aria-checked={lora.enabled}
            title={lora.enabled ? locale.t("generation.lora.disable") : locale.t("generation.lora.enable")}
          >
            <span
              class="absolute top-0.5 left-0.5 w-3 h-3 rounded-full bg-white transition-transform {lora.enabled
                ? 'translate-x-4'
                : ''}"
            ></span>
          </button>

          <!-- Searchable LoRA selector -->
          <div class="relative flex-1 min-w-0">
            <button
              class="w-full bg-neutral-750 border border-neutral-600 rounded px-2 py-1 text-xs text-left truncate transition-colors {lora.enabled
                ? 'text-neutral-100 hover:border-neutral-500'
                : 'text-neutral-500'}"
              onclick={() => toggleLoraDropdown(i)}
            >
              {displayLoraName(lora.name)}
            </button>
            {#if showLoraDropdown === i}
              <div
                class="absolute z-50 mt-1 w-full bg-neutral-800 border border-neutral-700 rounded-lg shadow-xl max-h-48 overflow-hidden"
              >
                <input
                  type="text"
                  bind:value={loraSearches[i]}
                  placeholder={locale.t('generation.model.search_loras')}
                  title={locale.t('model_categories.search_hint')}
                  class="w-full bg-neutral-750 border-b border-neutral-700 px-2 py-1.5 text-xs text-neutral-100 placeholder-neutral-500 focus:outline-none"
                />
                <div bind:this={activeLoraDropdownListEl} class="overflow-y-auto max-h-36">
                  {#each filteredLorasForIndex(i) as match (match.name)}
                    <button
                      data-selected={isLoraSelected(i, match.name) ? "true" : undefined}
                      class="w-full text-left px-2 py-1 text-xs whitespace-normal break-words leading-snug transition-colors {isLoraSelected(i, match.name) ? 'bg-indigo-500/15 ring-1 ring-inset ring-indigo-500/40 text-indigo-200' : 'text-neutral-200 hover:bg-neutral-700'}"
                      onclick={() => selectLora(i, match.name)}
                    >
                      <span class="block break-words">{match.name}</span>
                      {#if match.categories.length > 0}
                        <span class="mt-0.5 flex flex-wrap gap-1">
                          {#each match.categories as cat (cat.id)}
                            <span
                              class="inline-flex max-w-full items-center truncate rounded-full px-1.5 py-px text-[9px] font-medium leading-tight"
                              style="background-color: {cat.color}; color: {categoryContrastText(cat.color)};"
                            >{cat.name}</span>
                          {/each}
                        </span>
                      {/if}
                    </button>
                  {/each}
                </div>
              </div>
            {/if}
          </div>

          <button
            onclick={() => {
              generation.removeLora(i);
              generation.saveSettings();
            }}
            class="text-neutral-500 hover:text-red-400 transition-colors text-sm leading-none shrink-0"
            title={locale.t('common.remove')}
          >
            &times;
          </button>
        </div>

        <!-- Strength sliders. One slider drives both strengths unless the
             user split them, or this LoRA already has two different values. -->
        {#if lora.name}
          <div class="space-y-1.5">
            {#if loraLinkedStrength && lora.strength_model === lora.strength_clip}
              {@render loraStrengthRow(
                locale.t('generation.model.lora_strength'),
                locale.t('generation.model.lora_strength_tip'),
                lora.strength_model,
                (v) => { lora.strength_model = v; lora.strength_clip = v; },
              )}
            {:else}
              {@render loraStrengthRow(
                locale.t('generation.model.lora_strength_model'),
                locale.t('generation.model.lora_strength_model_tip'),
                lora.strength_model,
                (v) => { lora.strength_model = v; },
              )}
              {@render loraStrengthRow(
                locale.t('generation.model.lora_strength_clip'),
                locale.t('generation.model.lora_strength_clip_tip'),
                lora.strength_clip,
                (v) => { lora.strength_clip = v; },
              )}
            {/if}
            <LoraTriggerInput name={lora.name} />
          </div>
        {/if}
      </div>
    {/each}
    {/if}
  </div>
  {/if}
</div>
