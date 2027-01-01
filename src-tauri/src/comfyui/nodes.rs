//! Auto-deploy bundled MooshieUI custom nodes into ComfyUI's custom_nodes directory.
//! The Python source is embedded at compile time and written to disk before ComfyUI starts.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::process::tokio_command_no_window;
use super::types::GenerationParams;

#[derive(Clone, Copy)]
struct RequiredCustomNodePackage {
    name: &'static str,
    git_url: &'static str,
    /// Full commit SHA the pack is installed at. Third-party packs run
    /// arbitrary Python inside ComfyUI and pull their own pip requirements,
    /// so installs are pinned (like the VDN pack in `h3_vdn.rs`) instead of
    /// taking whatever the default branch points at. Bump deliberately after
    /// reviewing upstream changes, and keep the Dockerfile's copy in step
    /// (checked by `dockerfile_node_pins_match`).
    git_rev: &'static str,
    source_subdir: Option<&'static str>,
    verify_nodes: &'static [&'static str],
    /// Requirements file to pip-install from, relative to the package root.
    /// Almost every pack ships `requirements.txt`, but not all
    /// (ComfyUI-Frame-Interpolation splits its deps into with/without-cupy
    /// variants), so the name is per-package rather than hardcoded.
    requirements_file: &'static str,
}

/// comfyui-krea2edit v2.0.0 (Krea 2 Identity / General Edit).
pub const KREA2_EDIT_PACK_REV: &str = "13ef60f20828949becada815d3cbc371eb5ccaab";

const SNAPREF_PACKAGE: RequiredCustomNodePackage = RequiredCustomNodePackage {
    name: "snapref",
    git_url: "https://github.com/ArcAnima/SnapRef.git",
    git_rev: "17f91ee098db14f203b81faa06d39c219fc8d312",
    source_subdir: Some("comfyui_nodes/snapref"),
    verify_nodes: &["SnapRefSimple"],
    requirements_file: "requirements.txt",
};

const ANIMA_ROLE_REF_KV_PACKAGE: RequiredCustomNodePackage = RequiredCustomNodePackage {
    name: "anima_role_ref_kv",
    git_url: "https://huggingface.co/AnticPan/Anima-Role-Ref-KV",
    git_rev: "54fa54cf949b3cba9f07dd015c8da570e406cdba",
    source_subdir: Some("comfyui"),
    verify_nodes: &["AnimaRoleRefKVApply"],
    requirements_file: "requirements.txt",
};

const STYLE_TRANSFER_PACKAGES: &[RequiredCustomNodePackage] = &[
    SNAPREF_PACKAGE,
    ANIMA_ROLE_REF_KV_PACKAGE,
    RequiredCustomNodePackage {
        name: "ComfyUi-Untwisting-RoPE",
        git_url: "https://github.com/BigStationW/ComfyUi-Untwisting-RoPE.git",
        git_rev: "b62f39cd22c0d72c83af4b1da7d6c95b6f1e26f3",
        source_subdir: None,
        verify_nodes: &["RFInversion", "UntwistingRoPE"],
        requirements_file: "requirements.txt",
    },
    RequiredCustomNodePackage {
        name: "ComfyUi-Scale-Image-to-Total-Pixels-Advanced",
        git_url: "https://github.com/BigStationW/ComfyUi-Scale-Image-to-Total-Pixels-Advanced.git",
        git_rev: "79e831097bb7a76ade3a28359300e62332086c42",
        source_subdir: None,
        verify_nodes: &["ImageScaleToTotalPixelsX"],
        requirements_file: "requirements.txt",
    },
    // Anima ReStyler (image_edit mode): patches the model so a reference latent
    // is concatenated along the temporal dimension during sampling. Pure-Python,
    // ships no requirements.txt — the clone is the entire install.
    RequiredCustomNodePackage {
        name: "ComfyUI-Cosmos-Reference",
        git_url: "https://github.com/Mirumo0u0/ComfyUI-Cosmos-Reference.git",
        git_rev: "6fd6b27e7c72847d69ad74f4c9cb68ce91b319df",
        source_subdir: None,
        verify_nodes: &["ApplyCosmosReferenceLatent"],
        requirements_file: "requirements.txt",
    },
    // Anima character reference (Style Reference panel): one node that patches
    // the model with the reference adapter LoRA and reference guidance, for a
    // plain KSampler. Pure-Python, ships no requirements.txt.
    RequiredCustomNodePackage {
        name: "ComfyUI-Anima-Ref-Adapter",
        git_url: "https://github.com/ElectronGirl/ComfyUI-Anima-Ref-Adapter.git",
        git_rev: "bd1e094a2592f40b085e423a1a507b4c288ba9f1",
        source_subdir: None,
        verify_nodes: &["AnimaRefAdapter"],
        requirements_file: "requirements.txt",
    },
    // Krea 2 Identity Edit / General Edit (image_edit mode): a model patch
    // that adds the reference as clean in-context tokens, and an encoder that
    // shows Qwen3-VL the reference with the instruction. Apache-2.0,
    // pure Python, no requirements file. v2.0.0 (reference placement).
    RequiredCustomNodePackage {
        name: "comfyui-krea2edit",
        git_url: "https://github.com/lbouaraba/comfyui-krea2edit.git",
        git_rev: KREA2_EDIT_PACK_REV,
        source_subdir: None,
        verify_nodes: &["Krea2EditModelPatch", "Krea2EditGroundedEncode"],
        requirements_file: "requirements.txt",
    },
];

/// Anima Reference Adapter v2 LoRA. `AnimaRefAdapter` loads it by this exact
/// filename from `models/loras/` (and downloads it there itself when it is
/// missing); the Style Reference panel's download button saves it under the
/// same name (see StyleReferenceSection.svelte).
pub const ANIMA_REF_ADAPTER_LORA_FILENAME: &str = "anima_ref_adapter_v2_r64.safetensors";

/// Anima Edit LoRA used by the ReStyler image_edit workflow. The template loads
/// it by this exact filename; the frontend download button must save it under
/// the same name (see ImageEditSettings.svelte).
pub const ANIMA_EDIT_LORA_FILENAME: &str = "AnimeEditV2.safetensors";
/// Civitai "Anima Edit" v2.0 (model 2650553, version 3089149).
pub const ANIMA_EDIT_LORA_URL: &str = "https://civitai.com/api/download/models/3089149";

// GGUF-quantized diffusion models / text encoders cannot be loaded by core
// ComfyUI loaders; the workflow builder emits UnetLoaderGGUF / CLIPLoaderGGUF
// for .gguf files, which this package provides.
const GGUF_PACKAGES: &[RequiredCustomNodePackage] = &[RequiredCustomNodePackage {
    name: "ComfyUI-GGUF",
    git_url: "https://github.com/city96/ComfyUI-GGUF.git",
    git_rev: "6ea2651e7df66d7585f6ffee804b20e92fb38b8a",
    source_subdir: None,
    verify_nodes: &["UnetLoaderGGUF", "CLIPLoaderGGUF"],
    requirements_file: "requirements.txt",
}];

// Anima ControlNet-LLLite is deliberately absent: ComfyUI ships
// `ModelPatchLoader` + `AnimaLLLiteApply` in core (comfy_extras/nodes_model_patch.py)
// since v0.29.0, and `load_custom_node` ignores custom classes that shadow core
// names, so installing kohya-ss/ComfyUI-Anima-LLLite could never take effect and
// only made the app emit the unreachable third-party input shape (#522).
const REQUIRED_CONTROLNET_PACKAGES: &[RequiredCustomNodePackage] = &[RequiredCustomNodePackage {
    name: "comfyui_controlnet_aux",
    git_url: "https://github.com/Fannovel16/comfyui_controlnet_aux.git",
    git_rev: "59b1fc411ede8623b2997855b8018f0b3b6cf49f",
    source_subdir: None,
    verify_nodes: &[
        "CannyEdgePreprocessor",
        "DepthAnythingV2Preprocessor",
        "OpenposePreprocessor",
        "LineArtPreprocessor",
        "ScribblePreprocessor",
        "HEDPreprocessor",
        "FakeScribblePreprocessor",
    ],
    requirements_file: "requirements.txt",
}];

// RIFE 2x frame interpolation for video generation. Installed lazily from the
// video settings panel rather than at startup: the pack is only useful in video
// mode, and its checkpoint is a separate ~20 MB download.
const RIFE_PACKAGE_DIR: &str = "ComfyUI-Frame-Interpolation";

const RIFE_PACKAGES: &[RequiredCustomNodePackage] = &[RequiredCustomNodePackage {
    name: RIFE_PACKAGE_DIR,
    git_url: "https://github.com/Fannovel16/ComfyUI-Frame-Interpolation.git",
    git_rev: "26545cc2dd95bc3d27f056016300673bdeee78f5",
    source_subdir: None,
    verify_nodes: &["RIFE VFI", "GMFSS Fortuna VFI"],
    // The pack ships no requirements.txt. `requirements-with-cupy.txt` pulls a
    // multi-hundred-MB CUDA-version-specific cupy wheel; the no-cupy file
    // installs taichi instead, which is the ops backend both the RIFE and
    // GMFSS Fortuna paths run on. The ops backend is imported lazily inside
    // each model's `vfi()` method.
    requirements_file: "requirements-no-cupy.txt",
}];

/// Checkpoint the `RIFE VFI` node is driven with. 2x interpolation of 24 fps
/// H3 output to 48 fps.
pub const RIFE_CKPT_FILENAME: &str = "rife49.pth";

/// Where to fetch the checkpoint from, tried in order. Downloading it up front
/// keeps the install inside the app's progress UI instead of stalling
/// mid-generation with no feedback.
///
/// These mirror the pack's own `BASE_MODEL_DOWNLOAD_URLS` plus its
/// `CKPT_FALLBACK_URLS` table. The pack's first-choice base
/// (styler00dollar/VSGAN-tensorrt-docker) now returns 404 for every checkpoint,
/// which is why that table exists at all, so a single hardcoded URL is not
/// survivable here either. Every mirror below serves a byte-identical
/// 21,345,274-byte file ([`RIFE_CKPT_SHA256`]), and each download is checked
/// against that length and hash, so a mirror can go stale but never swap in a
/// different (pickle, i.e. code-executing) checkpoint.
pub const RIFE_CKPT_URLS: &[&str] = &[
    "https://github.com/Fannovel16/ComfyUI-Frame-Interpolation/releases/download/models/rife49.pth",
    "https://huggingface.co/marduk191/rife/resolve/main/rife49.pth",
    "https://huggingface.co/MachineDelusions/RIFE/resolve/main/rife49.pth",
    "https://huggingface.co/Isi99999/Frame_Interpolation_Models/resolve/main/rife49.pth",
    "https://huggingface.co/hfmaster/models-moved/resolve/main/rife/rife49.pth",
];

/// Exact size of `rife49.pth`. A mirror that has been replaced by an HTML error
/// page or an LFS pointer still answers 200, so size is the cheap first guard,
/// and the download is aborted as soon as a mirror sends more than this.
const RIFE_CKPT_BYTES: u64 = 21_345_274;

/// SHA-256 of `rife49.pth`. The checkpoint is a torch pickle, which runs code on
/// load, so the bytes are pinned rather than trusted to whichever mirror
/// answered. Computed from the GitHub release asset and confirmed identical on
/// all four Hugging Face mirrors in [`RIFE_CKPT_URLS`].
const RIFE_CKPT_SHA256: &str = "e55fd00f3cc184e3c65961f4bb827a9da022e78eed36b055242c0ac30000d533";

// MiniMax-H3 Turbo LoRA nodes, installed lazily from the video settings panel
// for the same reason as RIFE. The adapter file itself is not downloaded here:
// it lives in `models/loras/` and goes through the regular model downloader, so
// it gets the same per-file progress UI as the rest of the H3 stack.
const H3_TURBO_PACKAGE_DIR: &str = "ComfyUI-MiniMax-H3-Turbo";

const H3_TURBO_PACKAGES: &[RequiredCustomNodePackage] = &[RequiredCustomNodePackage {
    name: H3_TURBO_PACKAGE_DIR,
    git_url: "https://github.com/Larryvrh/ComfyUI-MiniMax-H3-Turbo.git",
    git_rev: "4274783a23afcfdbea3b4876cb79effd6c510785",
    source_subdir: None,
    verify_nodes: &["MiniMaxH3TurboLoRA", "MiniMaxH3TurboSampler"],
    // The pack ships no requirements file at all — it imports torch and comfy's
    // own modules only, so the clone is the entire install.
    // `ensure_custom_node_package` skips the pip stage when the file is absent.
    requirements_file: "requirements.txt",
}];

/// Turbo adapter filename, as served by `larryvrh/MiniMax-H3-Turbo-Lora`.
///
/// The repo publishes several checkpoints; v4/step600 EMA is the maintainer's
/// recommended one and the only one the app offers. Consumed by
/// `templates::video` as the default `lora_name`.
pub const H3_TURBO_LORA_FILENAME: &str = "minimax_h3_turbo_v4_step600_ema.safetensors";

/// Where the frontend downloads [`H3_TURBO_LORA_FILENAME`] from.
pub const H3_TURBO_LORA_URL: &str =
    "https://huggingface.co/larryvrh/MiniMax-H3-Turbo-Lora/resolve/main/minimax_h3_turbo_v4_step600_ema.safetensors";

// MiniMax-H3 TeaCache, installed lazily from the video settings panel for the
// same reason as Turbo: opt-in, video-only, and no reason to clone it at every
// startup for users who never touch the toggle.
const H3_TEACACHE_PACKAGE_DIR: &str = "ComfyUI-MiniMaxH3-TeaCache";

const H3_TEACACHE_PACKAGES: &[RequiredCustomNodePackage] = &[RequiredCustomNodePackage {
    name: H3_TEACACHE_PACKAGE_DIR,
    git_url: "https://github.com/Icyoung/ComfyUI-MiniMaxH3-TeaCache.git",
    git_rev: "4cbb50d69c73a19a5d6ec42c5aec1989d5a04b6f",
    source_subdir: None,
    verify_nodes: &["MiniMaxH3TeaCache"],
    // The pack's pyproject.toml declares no dependencies beyond ComfyUI itself
    // (pure torch, already provided by the host), and it ships no
    // requirements.txt at all — the clone is the entire install.
    // `ensure_custom_node_package` skips the pip stage when the file is absent.
    requirements_file: "requirements.txt",
}];

/// Substring present in [`format_missing_mooshie_nodes_error`] output.
pub const MISSING_MOOSHIE_NODES_MARKER: &str = "has not loaded required MooshieUI custom nodes";

/// Substring present in [`verify_required_controlnet_nodes`] error output.
pub const MISSING_CONTROLNET_NODES_MARKER: &str = "Required ControlNet custom nodes failed to load";

/// Substring present in [`verify_required_style_transfer_nodes`] error output.
pub const MISSING_STYLE_TRANSFER_NODES_MARKER: &str =
    "Required style transfer custom nodes failed to load";

/// Substring present in [`verify_required_gguf_nodes`] error output.
pub const MISSING_GGUF_NODES_MARKER: &str = "Required GGUF custom nodes failed to load";

/// Substring present in [`verify_required_rife_nodes`] error output.
pub const MISSING_RIFE_NODES_MARKER: &str = "Required RIFE custom nodes failed to load";

/// Substring present in [`verify_required_h3_director_nodes`] error output.
pub const MISSING_H3_DIRECTOR_NODES_MARKER: &str =
    "Required MiniMax H3 Director custom nodes failed to load";

/// Substring present in [`verify_required_h3_native_nodes`] error output.
pub const MISSING_H3_NATIVE_NODES_MARKER: &str = "Required MiniMax H3 video node failed to load";

/// Substring present in `verify_required_ipadapter_nodes` error output.
pub const MISSING_IPADAPTER_PLUS_NODES_MARKER: &str =
    "Required IP-Adapter Plus custom nodes failed to load";

// IP-Adapter Plus for SD1.5 and SDXL style reference. Installed lazily from the
// style reference panel: the pack is SDXL/SD1.5-only, so installing it for everyone
// on Flux-only setups would be silent waste. The IPAdapterUnifiedLoader auto-selects
// adapter + clip_vision from the preset; the user must place the model files manually
// (or via the style reference panel's download links).
const IPADAPTER_PLUS_PACKAGE_DIR: &str = "ComfyUI_IPAdapter_plus";

const IPADAPTER_PLUS_PACKAGES: &[RequiredCustomNodePackage] = &[RequiredCustomNodePackage {
    name: IPADAPTER_PLUS_PACKAGE_DIR,
    git_url: "https://github.com/cubiq/ComfyUI_IPAdapter_plus.git",
    git_rev: "a0f451a5113cf9becb0847b92884cb10cbdec0ef",
    source_subdir: None,
    verify_nodes: &["IPAdapterUnifiedLoader", "IPAdapterAdvanced"],
    requirements_file: "requirements.txt",
}];

const REQUIRED_MOOSHIE_NODE_CLASSES: &[&str] = &[
    "MooshieYuE2Plan",
    "MooshieYuE2Music",
    "MooshieMusicLoadAudio",
    "MooshieAudioLatentMask",
    "MooshieAudioLatentExtend",
    "MooshieSaveImage",
    "MooshieSaveVideo",
    "MooshieH3SaveDraft",
    "MooshieH3LoadDraft",
    "MooshieH3UpscaleDraft",
    "MooshieH3RetakeMask",
    "MooshieH3RestoreAudio",
    "MooshieH3LivePreview",
    "MooshieLoadVideoPath",
    "MooshieLoadReferenceVideo",
    "MooshieFaceDetailer",
    "MooshieFaceDetect",
    "MooshieSegmentDetailer",
    "MooshieMaskDetailer",
    "MooshieSkinContrast",
    "MooshieSoftGuidance",
    "MooshieSmartGuidance",
    "MooshieCheckpointLoaderPath",
    "MooshieDiffusionLoaderPath",
    "NanoSaurLoader",
    "MooshieKolorsLoader",
    "ApplyTiledDiffusion",
    "MooshieAnimaTeaCache",
    "MooshieSigmaTail",
    "MooshieResumeEdit",
    "MooshieAnimaArtStyle",
];

const MOOSHIE_NODES_INIT: &str = include_str!("mooshie_nodes.py");
/// 1x skin contrast model for the Moody Moss workflow's skin pass (175 KB).
const SKIN_CONTRAST_WEIGHTS: &[u8] =
    include_bytes!("../../../comfyui-nodes/skin_contrast_1x.safetensors");
// Python deps the mooshie-nodes package imports but ComfyUI does not ship.
// `ultralytics` (YOLOv8) backs the face-detailer node. torch/torchvision are
// already provided by ComfyUI's own requirements, so they are not repeated.
// Pinned per the project's supply-chain policy (docs/BOT_REVIEW_TRIAGE.md); this
// is the version verified against the bundled ComfyUI torch.
const MOOSHIE_NODES_REQUIREMENTS: &str = "ultralytics==8.4.75\n";
const TILED_DIFFUSION_PY: &str = include_str!("../../../comfyui-nodes/nodes_tiled_diffusion.py");
const GUIDANCE_PY: &str = include_str!("../../../comfyui-nodes/nodes_guidance.py");
const ANIMA_TEACACHE_PY: &str = include_str!("../../../comfyui-nodes/nodes_anima_teacache.py");
/// Combined flat file: nodes.py content + NODE_CLASS_MAPPINGS.
/// Deployed as a single top-level file to avoid the circular import that occurs when a
/// package named `nodes.py` tries to `import nodes` (ComfyUI's own nodes.py) while
/// ComfyUI's nodes.py is still being initialized.
const SDXL_FLUX2VAE_PY: &str =
    include_str!("../../../comfyui-nodes/nodes_sdxl_flux2vae_combined.py");

// ── Nanosaur custom node package (NanoSaurLoader) ────────────────────────────
const NANOSAUR_INIT_PY: &str = include_str!("../../../comfyui-nodes/nanosaur_support/__init__.py");
const NANOSAUR_NODES_PY: &str = include_str!("../../../comfyui-nodes/nanosaur_support/nodes.py");
const NANOSAUR_MODEL_PY: &str = include_str!("../../../comfyui-nodes/nanosaur_support/model.py");
const NANOSAUR_TEXT_ENCODER_PY: &str =
    include_str!("../../../comfyui-nodes/nanosaur_support/text_encoder.py");
const NANOSAUR_VAE_PY: &str = include_str!("../../../comfyui-nodes/nanosaur_support/vae.py");

// ── Kolors custom node package (MooshieKolorsLoader) ─────────────────────────
// Kolors' UNet and its ChatGLM3-6B text encoder, built on ComfyUI's own model
// classes and ops so core CLIPTextEncode, KSampler and LoraLoader drive them.
// The ChatGLM3 tokenizer is part of the Kolors release, so the node fetches it
// (pinned, SHA-256 checked) beside the encoder instead of it being bundled.
const KOLORS_INIT_PY: &str = include_str!("../../../comfyui-nodes/kolors_support/__init__.py");
const KOLORS_NODES_PY: &str = include_str!("../../../comfyui-nodes/kolors_support/nodes.py");
const KOLORS_MODEL_PY: &str = include_str!("../../../comfyui-nodes/kolors_support/model.py");
const KOLORS_TEXT_ENCODER_PY: &str =
    include_str!("../../../comfyui-nodes/kolors_support/text_encoder.py");

// ── MiniMax H3 Director package (video mode) ─────────────────────────────────
// Vendored from ComfyUI-MiniMaxH3-Director v0.1.5 (GPL-3.0); see
// comfyui-nodes/minimax_director/LICENSE. Node classes are namespaced Mooshie* so
// this copy coexists with the upstream pack if a user also installs it.
//
// Deliberately NOT in REQUIRED_MOOSHIE_NODE_CLASSES: that list gates every
// generation, including image mode, and these nodes need ComfyUI >= 0.30's
// comfy_extras/nodes_minimax_h3. A remote or older ComfyUI would otherwise fail
// image generation over a video-only node. Video mode calls
// verify_required_h3_director_nodes() instead.
const MINIMAX_DIRECTOR_INIT_PY: &str =
    include_str!("../../../comfyui-nodes/minimax_director/__init__.py");
const MINIMAX_DIRECTOR_CORE_PY: &str =
    include_str!("../../../comfyui-nodes/minimax_director/minimax_core.py");
const MINIMAX_DIRECTOR_PLAN_PY: &str =
    include_str!("../../../comfyui-nodes/minimax_director/minimax_plan.py");
const MINIMAX_DIRECTOR_MEDIA_PY: &str =
    include_str!("../../../comfyui-nodes/minimax_director/minimax_media.py");
const MINIMAX_DIRECTOR_NODE_PY: &str =
    include_str!("../../../comfyui-nodes/minimax_director/minimax_director.py");
const MINIMAX_DIRECTOR_RETAKE_PY: &str =
    include_str!("../../../comfyui-nodes/minimax_director/minimax_retake.py");
/// GPL-3.0 requires the licence text travel with the source, so it is deployed
/// alongside the modules rather than left behind in the app bundle.
const MINIMAX_DIRECTOR_LICENSE: &str =
    include_str!("../../../comfyui-nodes/minimax_director/LICENSE");

/// Node classes provided by the vendored MiniMax H3 Director package.
const REQUIRED_H3_DIRECTOR_NODE_CLASSES: &[&str] = &["MooshieH3Director", "MooshieH3RetakeStitch"];

/// Ensure all bundled MooshieUI custom nodes exist in ComfyUI's custom_nodes directory.
/// Always overwrites to keep in sync with the app version.
pub fn ensure_mooshie_nodes(comfyui_path: &str) -> Result<(), String> {
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");

    // ── mooshie-nodes package (face detailer, etc.) ──────────────────────────
    let mooshie_dir = custom_nodes.join("mooshie-nodes");
    std::fs::create_dir_all(&mooshie_dir).map_err(|e| {
        format!(
            "Failed to create mooshie-nodes directory at '{}': {}",
            mooshie_dir.display(),
            e
        )
    })?;

    let init_path = mooshie_dir.join("__init__.py");
    for (name, content) in [
        (
            "h3_drafts.py",
            include_str!("../../../comfyui-nodes/h3_drafts.py"),
        ),
        (
            "h3_upscaler.py",
            include_str!("../../../comfyui-nodes/h3_upscaler.py"),
        ),
        (
            "h3_preview.py",
            include_str!("../../../comfyui-nodes/h3_preview.py"),
        ),
        (
            "h3_upscaler.LICENSE",
            include_str!("../../../comfyui-nodes/h3_upscaler.LICENSE"),
        ),
        (
            "anima_art_style.py",
            include_str!("../../../comfyui-nodes/anima_art_style.py"),
        ),
        (
            "anima_art_style.LICENSE",
            include_str!("../../../comfyui-nodes/anima_art_style.LICENSE"),
        ),
        (
            "gguf_compat.py",
            include_str!("../../../comfyui-nodes/gguf_compat.py"),
        ),
        (
            "int8_compat.py",
            include_str!("../../../comfyui-nodes/int8_compat.py"),
        ),
    ] {
        std::fs::write(mooshie_dir.join(name), content).map_err(|e| e.to_string())?;
    }
    // Weights MooshieSkinContrast loads from its own folder (CC0-1.0).
    for (name, content) in [
        ("skin_contrast_1x.safetensors", SKIN_CONTRAST_WEIGHTS),
        (
            "skin_contrast_1x.LICENSE",
            include_bytes!("../../../comfyui-nodes/skin_contrast_1x.LICENSE").as_slice(),
        ),
    ] {
        std::fs::write(mooshie_dir.join(name), content).map_err(|e| e.to_string())?;
    }
    std::fs::write(&init_path, MOOSHIE_NODES_INIT).map_err(|e| {
        format!(
            "Failed to write mooshie-nodes/__init__.py at '{}': {}",
            init_path.display(),
            e
        )
    })?;

    // The face-detailer node does `from ultralytics import YOLO`, which is not a
    // stock ComfyUI dependency. Declare it here so ensure_mooshie_node_requirements()
    // pip-installs it into the venv; otherwise the node fails at run time with
    // "No module named 'ultralytics'".
    let mooshie_reqs = mooshie_dir.join("requirements.txt");
    std::fs::write(&mooshie_reqs, MOOSHIE_NODES_REQUIREMENTS).map_err(|e| {
        format!(
            "Failed to write mooshie-nodes/requirements.txt at '{}': {}",
            mooshie_reqs.display(),
            e
        )
    })?;

    // ── Tiled Diffusion node (required for upscale mode) ─────────────────────
    // Deployed as a top-level file so ComfyUI's comfy_entrypoint discovery works.
    let tiled_path = custom_nodes.join("nodes_tiled_diffusion.py");
    std::fs::write(&tiled_path, TILED_DIFFUSION_PY).map_err(|e| {
        format!(
            "Failed to write nodes_tiled_diffusion.py at '{}': {}",
            tiled_path.display(),
            e
        )
    })?;

    // ── Guidance nodes (Soft Guidance + Smart Guidance) ──────────────────────
    let guidance_path = custom_nodes.join("nodes_guidance.py");
    std::fs::write(&guidance_path, GUIDANCE_PY).map_err(|e| {
        format!(
            "Failed to write nodes_guidance.py at '{}': {}",
            guidance_path.display(),
            e
        )
    })?;

    // ── Anima TeaCache (step-caching for the Anima/Cosmos-Predict2 DiT) ──────
    let anima_teacache_path = custom_nodes.join("nodes_anima_teacache.py");
    std::fs::write(&anima_teacache_path, ANIMA_TEACACHE_PY).map_err(|e| {
        format!(
            "Failed to write nodes_anima_teacache.py at '{}': {}",
            anima_teacache_path.display(),
            e
        )
    })?;

    // ── SDXL Flux2VAE ComfyUI Node (required for Mugen/Flux2VAE SDXL models) ─
    // Deployed as a single flat .py file (not a package) so that `import nodes` inside
    // the file resolves unambiguously to ComfyUI's root nodes.py, avoiding a circular
    // import that occurs when using a package with its own nodes.py submodule.
    // Any stale package directory from a previous deployment is removed first.
    let flux2vae_stale_dir = custom_nodes.join("sdxl-flux2vae-comfyui-node");
    if flux2vae_stale_dir.exists() {
        std::fs::remove_dir_all(&flux2vae_stale_dir).map_err(|e| {
            format!(
                "Failed to remove stale sdxl-flux2vae-comfyui-node directory: {}",
                e
            )
        })?;
    }

    let flux2vae_path = custom_nodes.join("nodes_sdxl_flux2vae.py");
    std::fs::write(&flux2vae_path, SDXL_FLUX2VAE_PY).map_err(|e| {
        format!(
            "Failed to write nodes_sdxl_flux2vae.py at '{}': {}",
            flux2vae_path.display(),
            e
        )
    })?;

    // ── Nanosaur custom node package (NanoSaurLoader) ────────────────────────
    let nanosaur_dir = custom_nodes.join("nanosaur_support");
    std::fs::create_dir_all(&nanosaur_dir).map_err(|e| {
        format!(
            "Failed to create nanosaur_support directory at '{}': {}",
            nanosaur_dir.display(),
            e
        )
    })?;

    for (name, content) in [
        ("__init__.py", NANOSAUR_INIT_PY),
        ("nodes.py", NANOSAUR_NODES_PY),
        ("model.py", NANOSAUR_MODEL_PY),
        ("text_encoder.py", NANOSAUR_TEXT_ENCODER_PY),
        ("vae.py", NANOSAUR_VAE_PY),
    ] {
        let path = nanosaur_dir.join(name);
        std::fs::write(&path, content).map_err(|e| {
            format!(
                "Failed to write nanosaur_support/{} at '{}': {}",
                name,
                path.display(),
                e
            )
        })?;
    }

    // ── Kolors custom node package (MooshieKolorsLoader) ─────────────────────
    let kolors_dir = custom_nodes.join("kolors_support");
    std::fs::create_dir_all(&kolors_dir).map_err(|e| {
        format!(
            "Failed to create kolors_support directory at '{}': {}",
            kolors_dir.display(),
            e
        )
    })?;
    for (name, content) in [
        ("__init__.py", KOLORS_INIT_PY),
        ("nodes.py", KOLORS_NODES_PY),
        ("model.py", KOLORS_MODEL_PY),
        ("text_encoder.py", KOLORS_TEXT_ENCODER_PY),
    ] {
        let path = kolors_dir.join(name);
        std::fs::write(&path, content).map_err(|e| {
            format!(
                "Failed to write kolors_support/{} at '{}': {}",
                name,
                path.display(),
                e
            )
        })?;
    }

    // ── MiniMax H3 Director package (video mode timeline) ────────────────────
    // A package rather than a flat file: the modules import each other relatively
    // (`from . import minimax_plan as plan`).
    let director_dir = custom_nodes.join("minimax_director");
    std::fs::create_dir_all(&director_dir).map_err(|e| {
        format!(
            "Failed to create minimax_director directory at '{}': {}",
            director_dir.display(),
            e
        )
    })?;

    for (name, content) in [
        ("__init__.py", MINIMAX_DIRECTOR_INIT_PY),
        ("minimax_core.py", MINIMAX_DIRECTOR_CORE_PY),
        ("minimax_plan.py", MINIMAX_DIRECTOR_PLAN_PY),
        ("minimax_media.py", MINIMAX_DIRECTOR_MEDIA_PY),
        ("minimax_director.py", MINIMAX_DIRECTOR_NODE_PY),
        ("minimax_retake.py", MINIMAX_DIRECTOR_RETAKE_PY),
        ("LICENSE", MINIMAX_DIRECTOR_LICENSE),
    ] {
        let path = director_dir.join(name);
        std::fs::write(&path, content).map_err(|e| {
            format!(
                "Failed to write minimax_director/{} at '{}': {}",
                name,
                path.display(),
                e
            )
        })?;
    }

    log::info!(
        "Deployed mooshie custom nodes to {}",
        custom_nodes.display()
    );
    Ok(())
}

/// Install the Python dependencies the bundled mooshie-nodes package imports
/// (currently `ultralytics`, used by the face-detailer node). Hash-stamped via
/// install_requirements_if_needed, so it only runs once per requirements.txt
/// change. Failures are non-fatal and only logged: core generation keeps
/// working, the face-detailer node stays unavailable until the install succeeds.
pub async fn ensure_mooshie_node_requirements(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let target_dir = Path::new(comfyui_path)
        .join("custom_nodes")
        .join("mooshie-nodes");
    let requirements = target_dir.join("requirements.txt");
    if !requirements.exists() {
        return Ok(());
    }

    if let Err(e) = install_requirements_if_needed(
        &requirements,
        &target_dir,
        venv_path,
        network_proxy,
        pip_index_url,
        "mooshie-nodes",
    )
    .await
    {
        log::warn!(
            "mooshie-nodes requirements (ultralytics) install failed (optional): {}. \
             The face-detailer node will be unavailable until this succeeds. \
             If pip timed out, set Settings → Connection → PyPI mirror URL.",
            e
        );
    }

    Ok(())
}

/// Ensure all ControlNet custom-node packages used by MooshieUI presets are
/// present before ComfyUI boots. Requirements are installed once per
/// requirements.txt content hash, then reinstalled only if the file changes.
pub async fn ensure_required_controlnet_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    let mut failures = Vec::new();
    for package in REQUIRED_CONTROLNET_PACKAGES {
        if let Err(e) = ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            *package,
        )
        .await
        {
            log::warn!(
                "ControlNet custom node '{}' setup failed (optional): {}",
                package.name,
                e
            );
            failures.push(format!("{}: {}", package.name, e));
        }
    }

    if failures.is_empty() {
        log::info!("Ensured required ControlNet custom node packages");
    } else {
        log::warn!(
            "Some ControlNet custom node packages could not be installed ({}). \
             Core MooshieUI generation still works; built-in ControlNet presets may fail until these install. \
             If pip timed out, set Settings → Connection → PyPI mirror URL (e.g. Tsinghua) in addition to any proxy.",
            failures.join("; ")
        );
    }
    Ok(())
}

/// Ensure Untwisting RoPE and related style-transfer custom nodes are present.
/// Failures are logged as warnings and do not block core startup.
pub async fn ensure_required_style_transfer_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    let mut failures = Vec::new();
    for package in STYLE_TRANSFER_PACKAGES {
        if let Err(e) = ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            *package,
        )
        .await
        {
            log::warn!(
                "Style transfer custom node '{}' setup failed (optional): {}",
                package.name,
                e
            );
            failures.push(format!("{}: {}", package.name, e));
        }
    }

    if failures.is_empty() {
        log::info!("Ensured required style transfer custom node packages");
    } else {
        log::warn!(
            "Some style transfer custom node packages could not be installed ({}). \
             Anima style transfer, the Anima ReStyler and/or Krea 2 Identity/General Edit are \
             unavailable until these install.",
            failures.join("; ")
        );
    }
    Ok(())
}

/// Ensure the ComfyUI-GGUF loader nodes are present so .gguf diffusion models
/// and text encoders can be used. Failures are logged as warnings and do not
/// block core startup.
pub async fn ensure_required_gguf_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    let mut failures = Vec::new();
    for package in GGUF_PACKAGES {
        if let Err(e) = ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            *package,
        )
        .await
        {
            log::warn!(
                "GGUF custom node '{}' setup failed (optional): {}",
                package.name,
                e
            );
            failures.push(format!("{}: {}", package.name, e));
        }
    }

    if failures.is_empty() {
        log::info!("Ensured required GGUF custom node packages");
    } else {
        log::warn!(
            "Some GGUF custom node packages could not be installed ({}). \
             GGUF (.gguf) models are unavailable until these install.",
            failures.join("; ")
        );
    }
    Ok(())
}

/// Node packs the registered model architectures need
/// (`crate::architectures`), in the install shape of the hand-written lists.
fn architecture_packages() -> Vec<RequiredCustomNodePackage> {
    crate::architectures::node_packs()
        .into_iter()
        .map(|pack| RequiredCustomNodePackage {
            name: pack.name,
            git_url: pack.git_url,
            git_rev: pack.git_rev,
            source_subdir: pack.source_subdir,
            verify_nodes: pack.verify_nodes,
            requirements_file: pack.requirements_file,
        })
        .collect()
}

/// Ensure the custom node packs of every registered model architecture are
/// installed at their pinned commits. Failures are logged as warnings and do
/// not block startup: only that architecture is unavailable until they
/// install, and generating with it says so (`verify_architecture_nodes_for_generation`).
pub async fn ensure_required_architecture_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let packages = architecture_packages();
    if packages.is_empty() {
        return Ok(());
    }
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    let mut failures = Vec::new();
    for package in packages {
        if let Err(e) = ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            package,
        )
        .await
        {
            log::warn!(
                "Model architecture custom node '{}' setup failed (optional): {}",
                package.name,
                e
            );
            failures.push(format!("{}: {}", package.name, e));
        }
    }

    if failures.is_empty() {
        log::info!("Ensured model architecture custom node packages");
    } else {
        log::warn!(
            "Some model architecture custom node packages could not be installed ({}). \
             The models that need them are unavailable until these install.",
            failures.join("; ")
        );
    }
    Ok(())
}

/// Before generating with a registered architecture, check that ComfyUI has
/// the node classes its graph uses (its custom packs and the core nodes that
/// need a minimum ComfyUI version), so a missing one is reported with the fix
/// instead of ComfyUI's raw prompt-validation error.
pub async fn verify_architecture_nodes_for_generation(
    client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    params: &GenerationParams,
) -> Result<(), String> {
    let required = crate::architectures::required_node_classes(params)
        .into_iter()
        .chain(crate::templates::krea2_edit::required_node_classes(params));
    for (class, fix) in required {
        if !object_info_has_node_class(client, base_url, auth_token, class).await? {
            return Err(fix);
        }
    }
    Ok(())
}

/// Verify GGUF loader node classes (UnetLoaderGGUF / CLIPLoaderGGUF).
pub async fn verify_required_gguf_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<(), String> {
    let mut missing = Vec::new();

    for attempt in 0..5 {
        missing = missing_required_gguf_nodes(http_client, base_url).await?;
        if missing.is_empty() {
            log::info!("Verified required GGUF custom node classes");
            return Ok(());
        }

        if attempt < 4 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    Err(format!(
        "{}: {}. Check the ComfyUI log for custom-node import errors.",
        MISSING_GGUF_NODES_MARKER,
        missing.join(", ")
    ))
}

/// Directory the frame-interpolation pack loads RIFE checkpoints from.
///
/// Not ComfyUI's `models/` tree: the pack resolves checkpoints relative to its
/// own source directory via `config.yaml`'s `ckpts_path: "./ckpts"`, and the
/// subdirectory is the model package name (`vfi_models/rife`).
pub fn rife_ckpt_dir(comfyui_path: &str) -> PathBuf {
    Path::new(comfyui_path)
        .join("custom_nodes")
        .join(RIFE_PACKAGE_DIR)
        .join("ckpts")
        .join("rife")
}

/// Whether the RIFE pack and its checkpoint are both present on disk.
///
/// Deliberately a disk check rather than a persisted config flag: a flag drifts
/// the moment a user deletes the pack, moves their ComfyUI install, or points
/// the app at a different one, and the failure mode is a queued generation that
/// dies on a missing node.
pub fn is_rife_installed(comfyui_path: &str) -> bool {
    if comfyui_path.trim().is_empty() {
        return false;
    }

    let package_dir = Path::new(comfyui_path)
        .join("custom_nodes")
        .join(RIFE_PACKAGE_DIR);
    if !package_dir.join("__init__.py").is_file() {
        return false;
    }

    // Written by `install_requirements_if_needed` only after pip succeeds, so
    // its presence distinguishes a finished install from a half-cloned one.
    if !package_dir.join(".mooshieui-requirements.sha256").is_file() {
        return false;
    }

    rife_ckpt_has_checkpoint(comfyui_path)
}

/// Whether a RIFE checkpoint of the pinned size sits on disk. Size-checked
/// rather than merely present so a truncated file left by an older build cannot
/// report the install as ready and then fail at generation time. Cheap enough
/// for status polling; [`install_rife`] also checks the hash.
fn rife_ckpt_has_checkpoint(comfyui_path: &str) -> bool {
    rife_ckpt_dir(comfyui_path)
        .join(RIFE_CKPT_FILENAME)
        .metadata()
        .map(|m| m.is_file() && m.len() == RIFE_CKPT_BYTES)
        .unwrap_or(false)
}

/// Whether the file at `path` is exactly the pinned RIFE checkpoint.
fn rife_ckpt_matches_pin(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.len() as u64 == RIFE_CKPT_BYTES
        && format!("{:x}", Sha256::digest(&bytes)) == RIFE_CKPT_SHA256
}

/// Install the frame-interpolation pack that provides `RIFE VFI`.
///
/// Unlike the startup pack helpers this returns `Err` on failure instead of
/// logging a warning: it runs from a user-initiated install action, where
/// reporting success and then failing at generation time would be a lie.
pub async fn ensure_required_rife_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    for package in RIFE_PACKAGES {
        ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            *package,
        )
        .await
        .map_err(|e| format!("{}: {}", package.name, e))?;
    }

    log::info!("Ensured RIFE frame interpolation custom node package");
    Ok(())
}

/// Verify ComfyUI actually loaded the `RIFE VFI` node class.
pub async fn verify_required_rife_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<(), String> {
    let mut missing = Vec::new();

    for attempt in 0..5 {
        missing = missing_packages_nodes(http_client, base_url, RIFE_PACKAGES).await?;
        if missing.is_empty() {
            log::info!("Verified RIFE custom node classes");
            return Ok(());
        }

        if attempt < 4 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    Err(format!(
        "{}: {}. Check the ComfyUI log for custom-node import errors.",
        MISSING_RIFE_NODES_MARKER,
        missing.join(", ")
    ))
}

/// Ensure the ComfyUI_IPAdapter_plus custom-node package is cloned and its
/// pip deps are installed. Called lazily from the style reference panel.
pub async fn ensure_required_ipadapter_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let custom_nodes = std::path::Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    for package in IPADAPTER_PLUS_PACKAGES {
        ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            *package,
        )
        .await
        .map_err(|e| {
            format!(
                "{}: {}: {}",
                MISSING_IPADAPTER_PLUS_NODES_MARKER, package.name, e
            )
        })?;
    }

    log::info!("Ensured required IP-Adapter Plus custom node packages");
    Ok(())
}

/// Verify that IPAdapterUnifiedLoader and IPAdapterAdvanced are available in ComfyUI.
pub async fn verify_required_ipadapter_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<(), String> {
    let missing = missing_packages_nodes(http_client, base_url, IPADAPTER_PLUS_PACKAGES).await?;
    if missing.is_empty() {
        log::info!("Verified required IP-Adapter Plus custom node classes");
        Ok(())
    } else {
        Err(format!(
            "{}: missing classes: {}",
            MISSING_IPADAPTER_PLUS_NODES_MARKER,
            missing.join(", ")
        ))
    }
}

/// Install the RIFE frame-interpolation pack and its checkpoint.
///
/// `on_progress(step, message, done)` is invoked for each stage so the desktop
/// command (Tauri emit) and the browser-mode handler (SSE broadcast) report
/// progress identically from one implementation.
pub async fn install_rife(
    http_client: &reqwest::Client,
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
    on_progress: &(dyn Fn(&str, &str, bool) + Send + Sync),
) -> Result<(), String> {
    if comfyui_path.trim().is_empty() {
        return Err("ComfyUI path is not configured".to_string());
    }

    on_progress("clone", "Installing frame interpolation nodes...", false);
    ensure_required_rife_nodes(comfyui_path, venv_path, network_proxy, pip_index_url).await?;

    let ckpt_dir = rife_ckpt_dir(comfyui_path);
    let ckpt_path = ckpt_dir.join(RIFE_CKPT_FILENAME);
    let pinned = {
        let path = ckpt_path.clone();
        tokio::task::spawn_blocking(move || rife_ckpt_matches_pin(&path))
            .await
            .unwrap_or(false)
    };
    if pinned {
        on_progress("done", "RIFE frame interpolation is ready", true);
        return Ok(());
    }
    // A short or foreign file (a failed download, or one an older build took
    // from a mirror without a hash check) is not an install.
    let _ = std::fs::remove_file(&ckpt_path);

    std::fs::create_dir_all(&ckpt_dir).map_err(|e| {
        format!(
            "Failed to create RIFE checkpoint directory at '{}': {}",
            ckpt_dir.display(),
            e
        )
    })?;

    on_progress(
        "download",
        &format!("Downloading {}...", RIFE_CKPT_FILENAME),
        false,
    );
    download_rife_checkpoint(http_client, &ckpt_path, on_progress).await?;

    on_progress("done", "RIFE frame interpolation is ready", true);
    Ok(())
}

/// Download the RIFE checkpoint, falling back through [`RIFE_CKPT_URLS`] until
/// one mirror delivers it. Mirrors go stale independently (the pack's own
/// first choice already has), so a failure only surfaces once every mirror has
/// been tried, and the reported error names each one that failed.
async fn download_rife_checkpoint(
    http_client: &reqwest::Client,
    dest: &Path,
    on_progress: &(dyn Fn(&str, &str, bool) + Send + Sync),
) -> Result<(), String> {
    let mut failures: Vec<String> = Vec::new();

    for (index, url) in RIFE_CKPT_URLS.iter().enumerate() {
        if index > 0 {
            on_progress(
                "download",
                &format!(
                    "Retrying {} from mirror {} of {}...",
                    RIFE_CKPT_FILENAME,
                    index + 1,
                    RIFE_CKPT_URLS.len()
                ),
                false,
            );
        }

        match download_rife_checkpoint_from(http_client, url, dest, on_progress).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                log::warn!("RIFE checkpoint mirror {} failed: {}", url, e);
                failures.push(format!("{}: {}", url, e));
            }
        }
    }

    Err(format!(
        "Failed to download {} from any of {} mirrors.\n{}",
        RIFE_CKPT_FILENAME,
        RIFE_CKPT_URLS.len(),
        failures.join("\n")
    ))
}

/// Stream the RIFE checkpoint from one URL to a `.part` file, then rename it
/// into place so an interrupted download never leaves a truncated checkpoint
/// that [`is_rife_installed`] would report as ready.
async fn download_rife_checkpoint_from(
    http_client: &reqwest::Client,
    url: &str,
    dest: &Path,
    on_progress: &(dyn Fn(&str, &str, bool) + Send + Sync),
) -> Result<(), String> {
    use std::io::Write;

    let mut response = http_client
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }

    let total = response.content_length().unwrap_or(0);
    if total > RIFE_CKPT_BYTES {
        return Err(format!(
            "server announced {} bytes, expected {}",
            total, RIFE_CKPT_BYTES
        ));
    }
    let partial = dest.with_extension("part");
    let mut file = std::fs::File::create(&partial)
        .map_err(|e| format!("Failed to create '{}': {}", partial.display(), e))?;

    let mut downloaded: u64 = 0;
    let mut last_emit: u64 = 0;
    let mut hasher = Sha256::new();

    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(&partial);
                return Err(format!("transfer failed: {}", e));
            }
        };

        downloaded += chunk.len() as u64;
        // Never stream more than the pinned size to disk.
        if downloaded > RIFE_CKPT_BYTES {
            drop(file);
            let _ = std::fs::remove_file(&partial);
            return Err(format!(
                "served more than the expected {} bytes",
                RIFE_CKPT_BYTES
            ));
        }
        hasher.update(&chunk);
        if let Err(e) = file.write_all(&chunk) {
            drop(file);
            let _ = std::fs::remove_file(&partial);
            return Err(format!("Failed to write '{}': {}", partial.display(), e));
        }

        if downloaded - last_emit > 1024 * 1024 {
            last_emit = downloaded;
            // No Content-Length means no percentage; fall back to raw megabytes.
            let message = match (downloaded * 100).checked_div(total) {
                Some(percent) => format!("Downloading {} ({}%)", RIFE_CKPT_FILENAME, percent),
                None => format!(
                    "Downloading {} ({} MB)",
                    RIFE_CKPT_FILENAME,
                    downloaded >> 20
                ),
            };
            on_progress("download", &message, false);
        }
    }

    let flushed = file.flush();
    drop(file);
    if let Err(e) = flushed {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("Failed to flush '{}': {}", partial.display(), e));
    }

    if let Err(e) = check_rife_ckpt(downloaded, &format!("{:x}", hasher.finalize())) {
        let _ = std::fs::remove_file(&partial);
        return Err(e);
    }

    std::fs::rename(&partial, dest).map_err(|e| {
        let _ = std::fs::remove_file(&partial);
        format!(
            "Failed to move RIFE checkpoint into '{}': {}",
            dest.display(),
            e
        )
    })?;

    Ok(())
}

/// Accept a finished RIFE download only if it is exactly the pinned checkpoint.
fn check_rife_ckpt(downloaded: u64, sha256_hex: &str) -> Result<(), String> {
    if downloaded != RIFE_CKPT_BYTES {
        return Err(format!(
            "served {} bytes, expected {}",
            downloaded, RIFE_CKPT_BYTES
        ));
    }
    if sha256_hex != RIFE_CKPT_SHA256 {
        return Err(format!(
            "SHA-256 mismatch: expected {}, got {}",
            RIFE_CKPT_SHA256, sha256_hex
        ));
    }
    Ok(())
}

/// Whether the MiniMax-H3 Turbo node pack is present.
///
/// Unlike [`is_rife_installed`] this deliberately does not look for the
/// `.mooshieui-requirements.sha256` stamp: that file is written by
/// `install_requirements_if_needed`, which never runs for a pack that ships no
/// requirements file, so requiring it would report every successful install as
/// incomplete. The adapter file is not checked here either — it lives in
/// `models/loras/` and the frontend sees it in the shared model list.
pub fn is_h3_turbo_installed(comfyui_path: &str) -> bool {
    if comfyui_path.trim().is_empty() {
        return false;
    }

    Path::new(comfyui_path)
        .join("custom_nodes")
        .join(H3_TURBO_PACKAGE_DIR)
        .join("__init__.py")
        .is_file()
}

/// Clone the MiniMax-H3 Turbo node pack into `custom_nodes/`, on demand.
pub async fn ensure_required_h3_turbo_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    for package in H3_TURBO_PACKAGES {
        ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            *package,
        )
        .await
        .map_err(|e| format!("{}: {}", package.name, e))?;
    }

    log::info!("Ensured MiniMax-H3 Turbo custom node package");
    Ok(())
}

/// Install the MiniMax-H3 Turbo node pack.
///
/// Only the node pack: the ~744 MB adapter goes to `models/loras/` through the
/// regular model downloader so it shares the per-file progress UI with the rest
/// of the H3 stack. `on_progress(step, message, done)` keeps the desktop command
/// and the browser-mode handler reporting identically from one implementation.
pub async fn install_h3_turbo(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
    on_progress: &(dyn Fn(&str, &str, bool) + Send + Sync),
) -> Result<(), String> {
    if comfyui_path.trim().is_empty() {
        return Err("ComfyUI path is not configured".to_string());
    }

    on_progress("clone", "Installing MiniMax-H3 Turbo nodes...", false);
    ensure_required_h3_turbo_nodes(comfyui_path, venv_path, network_proxy, pip_index_url).await?;

    on_progress("done", "MiniMax-H3 Turbo nodes are ready", true);
    Ok(())
}

/// Whether the MiniMax-H3 TeaCache node pack is present.
///
/// Same rationale as [`is_h3_turbo_installed`]: no requirements stamp file to
/// check because the pack installs no requirements, so directory presence is
/// the only signal available up front.
pub fn is_h3_teacache_installed(comfyui_path: &str) -> bool {
    if comfyui_path.trim().is_empty() {
        return false;
    }

    Path::new(comfyui_path)
        .join("custom_nodes")
        .join(H3_TEACACHE_PACKAGE_DIR)
        .join("__init__.py")
        .is_file()
}

/// Clone the MiniMax-H3 TeaCache node pack into `custom_nodes/`, on demand.
pub async fn ensure_required_h3_teacache_nodes(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    let custom_nodes = Path::new(comfyui_path).join("custom_nodes");
    std::fs::create_dir_all(&custom_nodes).map_err(|e| {
        format!(
            "Failed to create ComfyUI custom_nodes directory at '{}': {}",
            custom_nodes.display(),
            e
        )
    })?;

    for package in H3_TEACACHE_PACKAGES {
        ensure_custom_node_package(
            &custom_nodes,
            venv_path,
            network_proxy,
            pip_index_url,
            *package,
        )
        .await
        .map_err(|e| format!("{}: {}", package.name, e))?;
    }

    log::info!("Ensured MiniMax-H3 TeaCache custom node package");
    Ok(())
}

/// Install the MiniMax-H3 TeaCache node pack, driven by the video settings
/// panel the first time the user enables the toggle. Emits `install:progress`
/// events with the same shape as `install_custom_node`.
pub async fn install_h3_teacache(
    comfyui_path: &str,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
    on_progress: &(dyn Fn(&str, &str, bool) + Send + Sync),
) -> Result<(), String> {
    if comfyui_path.trim().is_empty() {
        return Err("ComfyUI path is not configured".to_string());
    }

    on_progress("clone", "Installing MiniMax-H3 TeaCache nodes...", false);
    ensure_required_h3_teacache_nodes(comfyui_path, venv_path, network_proxy, pip_index_url)
        .await?;

    on_progress("done", "MiniMax-H3 TeaCache nodes are ready", true);
    Ok(())
}

/// Verify that ComfyUI actually loaded every custom node class required by the
/// built-in ControlNet presets. Directory presence alone is not enough because
/// custom-node import failures leave the class missing from /object_info.
pub async fn verify_required_controlnet_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<(), String> {
    let mut missing = Vec::new();

    for attempt in 0..5 {
        missing = missing_required_controlnet_nodes(http_client, base_url).await?;
        if missing.is_empty() {
            log::info!("Verified required ControlNet custom node classes");
            return Ok(());
        }

        if attempt < 4 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    Err(format!(
        "{}: {}. Check the ComfyUI log for custom-node import errors.",
        MISSING_CONTROLNET_NODES_MARKER,
        missing.join(", ")
    ))
}

/// Verify style-transfer node classes (Untwisting RoPE + image scaler).
pub async fn verify_required_style_transfer_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<(), String> {
    let mut missing = Vec::new();

    for attempt in 0..5 {
        missing = missing_required_style_transfer_nodes(http_client, base_url).await?;
        if missing.is_empty() {
            log::info!("Verified required style transfer custom node classes");
            return Ok(());
        }

        if attempt < 4 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    Err(format!(
        "{}: {}. Check the ComfyUI log for custom-node import errors.",
        MISSING_STYLE_TRANSFER_NODES_MARKER,
        missing.join(", ")
    ))
}

/// Verify ComfyUI loaded the vendored MiniMax H3 Director node classes.
///
/// Video-mode only. The package needs ComfyUI >= 0.30 (it delegates to
/// `comfy_extras/nodes_minimax_h3`), so an older or external server can be
/// perfectly healthy for image generation while missing these.
pub async fn verify_required_h3_director_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
) -> Result<(), String> {
    let mut missing = Vec::new();

    for attempt in 0..5 {
        missing.clear();
        for node_class in REQUIRED_H3_DIRECTOR_NODE_CLASSES {
            if !object_info_has_node_class(http_client, base_url, auth_token, node_class).await? {
                missing.push((*node_class).to_string());
            }
        }
        if missing.is_empty() {
            log::info!("Verified MiniMax H3 Director custom node classes");
            return Ok(());
        }

        if attempt < 4 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    Err(format!(
        "{}: {}. MooshieUI deploys these on start; fully stop ComfyUI/python.exe and start MooshieUI again so they load. They require ComfyUI 0.30 or newer.",
        MISSING_H3_DIRECTOR_NODES_MARKER,
        missing.join(", ")
    ))
}

/// Native ComfyUI-core node class the non-timeline video path builds into the
/// workflow for a given `video_variant` (see `templates::video::build`).
fn required_h3_native_node_class(video_variant: &str) -> &'static str {
    if video_variant == "fl2va" {
        "MiniMaxH3ImageToVideo"
    } else {
        "MiniMaxH3ReferenceToVideo"
    }
}

/// Verify ComfyUI exposes the native MiniMax H3 node the non-timeline video
/// path depends on for `video_variant`.
///
/// Unlike [`verify_required_h3_director_nodes`], this class ships inside
/// ComfyUI core itself (`comfy_extras/nodes_minimax_h3`, ComfyUI >= 0.30), not
/// a package MooshieUI deploys — so a missing class here means the fix is
/// updating ComfyUI, not restarting it.
pub async fn verify_required_h3_native_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    video_variant: &str,
) -> Result<(), String> {
    let node_class = required_h3_native_node_class(video_variant);

    for attempt in 0..5 {
        if object_info_has_node_class(http_client, base_url, auth_token, node_class).await? {
            log::info!("Verified required MiniMax H3 video node class ({node_class})");
            return Ok(());
        }
        if attempt < 4 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    Err(format!(
        "{}: {}. This node ships inside ComfyUI itself (it is not a MooshieUI custom node), and requires ComfyUI 0.30 or newer. Open Settings and run \"Update ComfyUI\", then try again.",
        MISSING_H3_NATIVE_NODES_MARKER, node_class
    ))
}

/// Verify the MiniMax H3 video node(s) a `generate` call actually needs are
/// loaded, before the workflow is submitted to ComfyUI.
///
/// A no-op outside video mode. Video mode branches into either the vendored
/// Director package (when a timeline drives the graph) or ComfyUI's native H3
/// node for the selected variant — same 0.30-or-newer requirement either way,
/// just two different sources for the class. Both the Tauri `generate`
/// command and the LAN web server `generate` route call this so neither can
/// drift out of sync with what `templates::video::build` actually emits.
fn required_video_core_nodes(params: &GenerationParams) -> Vec<&'static str> {
    match crate::templates::video::engine(params) {
        "ltx25" => {
            let mut req = vec![
                "LTXVConditioning",
                "EmptyLTXVLatentVideo",
                "LTXVEmptyLatentAudio",
                "LTXVConcatAVLatent",
                "LTXVSeparateAVLatent",
                "LTXVDualCFGGuider",
                "ManualSigmas",
                "VAEDecodeTiled",
                "LTXVAudioVAEDecode",
                "CreateVideo",
                "MooshieSaveVideo",
            ];
            let has_first = params
                .video_first_frame
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            let has_last = params
                .video_last_frame
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            if has_last {
                req.push("LTXVPreprocess");
                req.push("LTXVAddGuide");
                req.push("LTXVCropGuides");
            } else if has_first {
                req.push("LTXVPreprocess");
                req.push("LTXVImgToVideoInplace");
            }
            if params.video_two_stage_upscale
                && params
                    .video_latent_upscaler
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
            {
                req.push("LatentUpscaleModelLoader");
                req.push("LTXVLatentUpsampler");
            }
            if params
                .video_diffusion_model
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"))
            {
                req.push("UnetLoaderGGUF");
            }
            if params
                .video_clip_model
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"))
            {
                req.push("CLIPLoaderGGUF");
            }
            if params.video_context_windows {
                req.push("LTXVContextWindows");
            }
            req
        }
        "wan22" => {
            let mut req = vec!["ModelSamplingSD3", "CreateVideo", "MooshieSaveVideo"];
            match crate::templates::video_wan::wan_mode(params) {
                "ti2v_5b" => req.push("Wan22ImageToVideoLatent"),
                "i2v" => {
                    if params
                        .video_last_frame
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty())
                    {
                        req.push("WanFirstLastFrameToVideo");
                    } else {
                        req.push("WanImageToVideo");
                    }
                }
                "s2v" => {
                    req.extend([
                        "LoadAudio",
                        "AudioEncoderLoader",
                        "AudioEncoderEncode",
                        "WanSoundImageToVideo",
                        "LatentCut",
                        "LatentConcat",
                        "ImageFromBatch",
                    ]);
                    if crate::templates::video_wan::compute_wan_frame_length(
                        params.video_duration_seconds,
                    ) > crate::templates::video_wan::WAN_S2V_MAX_CHUNK_FRAMES
                    {
                        req.push("WanSoundImageToVideoExtend");
                    }
                }
                _ => req.push("EmptyHunyuanLatentVideo"),
            }
            if params.video_context_windows {
                req.push("WanContextWindowsManual");
            }
            if crate::templates::video_wan::is_dual_expert(params) {
                req.push("KSamplerAdvanced");
            }
            let uses_gguf_unet = params
                .video_diffusion_model
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"))
                || params
                    .video_low_noise_model
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"));
            if uses_gguf_unet {
                req.push("UnetLoaderGGUF");
            }
            if params
                .video_clip_model
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"))
            {
                req.push("CLIPLoaderGGUF");
            }
            req
        }
        "pan2" => {
            let mut req = vec!["Wan22ImageToVideoLatent", "CreateVideo", "MooshieSaveVideo"];
            if params
                .video_diffusion_model
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"))
            {
                req.push("UnetLoaderGGUF");
            }
            if params
                .video_clip_model
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"))
            {
                req.push("CLIPLoaderGGUF");
            }
            if matches!(
                params.sparse_attention.trim().to_ascii_lowercase().as_str(),
                "spark-attn" | "sol-attn" | "vsa"
            ) {
                req.push("BlockSparseAttention");
            }
            req
        }
        _ => vec![],
    }
}

fn clip_loader_supports_type(
    info: &serde_json::Value,
    loader_class: &str,
    clip_type: &str,
) -> bool {
    crate::commands::music::model_names(info, loader_class, "type")
        .iter()
        .any(|t| t == clip_type)
}

pub async fn verify_required_h3_nodes_for_generation(
    http_client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    params: &GenerationParams,
) -> Result<(), String> {
    if params.mode != "video" {
        return Ok(());
    }

    let engine = crate::templates::video::engine(params);
    if engine != "minimax_h3" {
        let info: serde_json::Value = super::gpu_manager::apply_bearer_auth(
            http_client.get(format!("{base_url}/object_info")),
            auth_token,
        )
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

        let (label, min_version) = match engine {
            "ltx25" => ("LTX-2.5", "v0.46.2+"),
            "pan2" => ("PAN 2", "v0.48.0+"),
            _ => ("Wan 2.2", "v0.46.2+"),
        };

        let missing: Vec<&str> = required_video_core_nodes(params)
            .into_iter()
            .filter(|class| info.get(*class).is_none())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "Missing ComfyUI node(s) for {} video generation: {}. Open Settings and run \"Update ComfyUI\" (ComfyUI {} required), or restart ComfyUI if custom nodes were recently updated.",
                label,
                missing.join(", "),
                min_version
            ));
        }
        if engine == "pan2" {
            let clip_loader = if params
                .video_clip_model
                .as_deref()
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".gguf"))
            {
                "CLIPLoaderGGUF"
            } else {
                "CLIPLoader"
            };
            if !clip_loader_supports_type(&info, clip_loader, "pan2") {
                return Err(
                    "Connected ComfyUI does not support PAN 2 yet (CLIPLoader type \"pan2\" missing). Open Settings and run \"Update ComfyUI\" (ComfyUI v0.48.0+ required)."
                        .into(),
                );
            }
        }
        return Ok(());
    }

    let timeline_drives = params
        .video_timeline_data
        .as_deref()
        .is_some_and(|data| !data.trim().is_empty());

    if timeline_drives {
        verify_required_h3_director_nodes(http_client, base_url, auth_token).await?;
    } else {
        verify_required_h3_native_nodes(http_client, base_url, auth_token, &params.video_variant)
            .await?;
    }
    if params.video_save_draft
        || crate::templates::video::acceleration(params) != "standard"
        || params.video_context_windows
    {
        let info: serde_json::Value = super::gpu_manager::apply_bearer_auth(
            http_client.get(format!("{base_url}/object_info")),
            auth_token,
        )
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
        if params.video_context_windows && info.get("MiniMaxH3ContextWindows").is_none() {
            return Err("Missing ComfyUI node MiniMaxH3ContextWindows. Open Settings and run \"Update ComfyUI\" (ComfyUI v0.50.0+ required).".into());
        }
        if params.video_save_draft
            && (info.get("MooshieH3SaveDraft").is_none()
                || info["MooshieSaveVideo"]["input"]["optional"]
                    .get("draft_id")
                    .is_none())
        {
            return Err("Update the MooshieUI custom nodes on the ComfyUI server and restart it to retain drafts.".into());
        }
        let has_ref_videos = params.video_variant == "ref2va"
            && params
                .video_timeline_data
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            && params.video_ref_videos.iter().any(|s| !s.trim().is_empty());
        if has_ref_videos && info.get("MooshieLoadReferenceVideo").is_none() {
            return Err("Update the MooshieUI custom nodes on the ComfyUI server and restart it to use reference videos.".into());
        }
        let required = match crate::templates::video::acceleration(params) {
            "vdn" => vec!["ApplyVDNH3"],
            "turbo" if crate::templates::video::lora_preset(params).is_some() => {
                vec!["LoraLoaderModelOnly", "MiniMaxH3SigmaShift"]
            }
            "turbo" => vec!["MiniMaxH3TurboLoRA", "MiniMaxH3TurboSampler"],
            _ => vec![],
        };
        for class in required {
            if info.get(class).is_none() {
                return Err(format!(
                    "The selected video method requires {class} on the connected ComfyUI server."
                ));
            }
        }
        // VAELoader validates its combo, so a missing taeh3 would otherwise fail
        // as a bare "value not in list" after queueing.
        if params.video_live_preview
            && !info["VAELoader"]["input"]["required"]["vae_name"][0]
                .as_array()
                .is_some_and(|names| {
                    names.iter().any(|n| {
                        n.as_str() == Some(crate::templates::video::H3_PREVIEW_TAE_FILENAME)
                    })
                })
        {
            return Err(format!(
                "Live preview needs {} in models/vae_approx on the connected ComfyUI server.",
                crate::templates::video::H3_PREVIEW_TAE_FILENAME
            ));
        }
        // PDD head banks (ComfyUI #15908) load through the stock LoRA loader, so
        // an older server accepts the file and renders noise instead of failing.
        // They shipped in v0.35.0 alongside the optional ref2va `vae` input
        // (#16065), which /object_info does expose, so that stands in for a
        // version check.
        if crate::templates::video::is_pdd_preset(params)
            && info["MiniMaxH3ReferenceToVideo"]["input"]["optional"]
                .get("vae")
                .is_none()
        {
            return Err(
                "PDD presets need ComfyUI v0.35.0 or newer on the connected server.".into(),
            );
        }
        if crate::templates::video::acceleration(params) == "vdn"
            && !info["ApplyVDNH3"]["input"]["required"]["vdn_checkpoint"][0]
                .as_array()
                .is_some_and(|items| {
                    items
                        .iter()
                        .any(|v| v.as_str() == Some(params.video_vdn_precision.checkpoint()))
                })
        {
            return Err(
                "Install the selected VDN precision on the connected ComfyUI server.".into(),
            );
        }
    }
    Ok(())
}

/// Verify that ComfyUI loaded the MooshieUI custom node classes required by
/// every generated workflow. If ComfyUI was already running when nodes were
/// deployed to disk, the files exist but /object_info will still be missing
/// these classes until the server is restarted.
pub async fn verify_required_mooshie_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<(), String> {
    let mut missing = Vec::new();

    for attempt in 0..5 {
        missing = missing_mooshie_nodes(http_client, base_url).await?;
        if missing.is_empty() {
            log::info!("Verified required MooshieUI custom node classes");
            return Ok(());
        }

        if attempt < 4 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }

    Err(format_missing_mooshie_nodes_error(&missing))
}

/// Build the user-facing missing-nodes error, including a ComfyUI log excerpt when available.
pub fn format_missing_mooshie_nodes_error(missing: &[String]) -> String {
    let mut msg = format!(
        "This ComfyUI server {}: {}. If MooshieUI just installed or updated the nodes, fully stop ComfyUI/python.exe, then start MooshieUI again so the custom nodes load. If this is a remote or external ComfyUI server, install the MooshieUI custom nodes there and restart that server.",
        MISSING_MOOSHIE_NODES_MARKER,
        missing.join(", ")
    );
    if let Some(log) = super::process::read_comfyui_log_tail(25) {
        msg.push_str("\n\nComfyUI log (last lines):\n");
        msg.push_str(&log);
    }
    msg
}

pub fn is_missing_mooshie_nodes_error(message: &str) -> bool {
    message.contains(MISSING_MOOSHIE_NODES_MARKER)
}

/// Parse missing node class names from a formatted missing-nodes error.
pub fn parse_missing_nodes_from_error(message: &str) -> Vec<String> {
    let Some(start) = message.find(MISSING_MOOSHIE_NODES_MARKER) else {
        return Vec::new();
    };
    let rest = &message[start + MISSING_MOOSHIE_NODES_MARKER.len()..];
    let Some(colon) = rest.find(':') else {
        return Vec::new();
    };
    let after = rest[colon + 1..].trim_start();
    let end = after.find('.').unwrap_or(after.len());
    after[..end]
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// JSON payload for `comfyui:server_error` / startup failures.
pub fn server_error_payload(error: &str, port: u16) -> serde_json::Value {
    let missing_nodes = parse_missing_nodes_from_error(error);
    let kind = if !missing_nodes.is_empty() {
        "missing_mooshie_nodes"
    } else if error.contains(MISSING_CONTROLNET_NODES_MARKER) {
        "missing_controlnet_nodes"
    } else if error.contains(MISSING_STYLE_TRANSFER_NODES_MARKER) {
        "missing_style_transfer_nodes"
    } else if error.contains(MISSING_IPADAPTER_PLUS_NODES_MARKER) {
        "missing_ipadapter_nodes"
    } else if error.contains("exited with") || error.contains("process exited") {
        "crashed"
    } else {
        "generic"
    };
    let log_excerpt = super::process::read_comfyui_log_tail(25);
    serde_json::json!({
        "error": error,
        "kind": kind,
        "missing_nodes": missing_nodes,
        "log_excerpt": log_excerpt,
        "port": port,
    })
}

fn installed_custom_node_matches_pin(target_dir: &Path, git_rev: &str) -> bool {
    if let Ok(stamped) = std::fs::read_to_string(target_dir.join(".mooshie-rev")) {
        if stamped.trim().eq_ignore_ascii_case(git_rev) {
            return true;
        }
    }
    if let Ok(head) = std::fs::read_to_string(target_dir.join(".git").join("HEAD")) {
        if head.trim().eq_ignore_ascii_case(git_rev) {
            let _ = std::fs::write(target_dir.join(".mooshie-rev"), format!("{git_rev}\n"));
            return true;
        }
    }
    false
}

async fn ensure_custom_node_package(
    custom_nodes: &Path,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
    package: RequiredCustomNodePackage,
) -> Result<(), String> {
    let target_dir = custom_nodes.join(package.name);

    if target_dir.exists() && !target_dir.is_dir() {
        return Err(format!(
            "Cannot install required custom node '{}': '{}' exists but is not a directory",
            package.name,
            target_dir.display()
        ));
    }

    if !target_dir.exists() {
        log::info!(
            "Installing required custom node '{}' from {} at {}",
            package.name,
            package.git_url,
            package.git_rev
        );
        clone_custom_node(
            package.git_url,
            package.git_rev,
            &target_dir,
            network_proxy,
            package.source_subdir,
        )
        .await?;
    } else if !installed_custom_node_matches_pin(&target_dir, package.git_rev) {
        log::info!(
            "Updating pinned custom node '{}' from {} to {}",
            package.name,
            package.git_url,
            package.git_rev
        );
        let new_dir = custom_nodes.join(format!(
            ".mooshie-upgrade-{}-{}",
            package.name,
            uuid::Uuid::new_v4()
        ));
        if let Err(e) = clone_custom_node(
            package.git_url,
            package.git_rev,
            &new_dir,
            network_proxy,
            package.source_subdir,
        )
        .await
        {
            let _ = std::fs::remove_dir_all(&new_dir);
            return Err(e);
        }
        let backup_dir = custom_nodes.join(format!(
            ".mooshie-backup-{}-{}",
            package.name,
            uuid::Uuid::new_v4()
        ));
        if let Err(e) = std::fs::rename(&target_dir, &backup_dir) {
            let _ = std::fs::remove_dir_all(&new_dir);
            return Err(format!("cannot back up '{}': {e}", target_dir.display()));
        }
        if let Err(e) = std::fs::rename(&new_dir, &target_dir) {
            let _ = std::fs::remove_dir_all(&new_dir);
            let _ = std::fs::rename(&backup_dir, &target_dir);
            return Err(format!("cannot replace '{}': {e}", target_dir.display()));
        }
        let _ = std::fs::remove_dir_all(&backup_dir);
    }

    let requirements = target_dir.join(package.requirements_file);
    if requirements.exists() {
        install_requirements_if_needed(
            &requirements,
            &target_dir,
            venv_path,
            network_proxy,
            pip_index_url,
            package.name,
        )
        .await?;
    }

    Ok(())
}

pub(crate) fn apply_network_proxy(cmd: &mut tokio::process::Command, network_proxy: Option<&str>) {
    if let Some(proxy) = network_proxy.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.env("HTTP_PROXY", proxy)
            .env("HTTPS_PROXY", proxy)
            .env("ALL_PROXY", proxy);
    }
}

/// Apply proxy env vars and an optional PyPI index to a pip or uv pip command.
pub(crate) fn apply_pip_install_options(
    cmd: &mut tokio::process::Command,
    use_uv: bool,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
) -> Result<(), String> {
    super::runtime::apply_constraints(cmd)?;
    apply_network_proxy(cmd, network_proxy);
    if let Some(url) = pip_index_url.map(str::trim).filter(|s| !s.is_empty()) {
        if use_uv {
            cmd.arg("--index-url").arg(url);
        } else {
            cmd.args(["-i", url]);
        }
    }
    Ok(())
}

/// Upper bound for one git step of a node-pack install. Installs run under the
/// ComfyUI lifecycle lock, so a hung fetch must not block startup forever.
const NODE_GIT_TIMEOUT: Duration = Duration::from_secs(300);

/// Run one non-interactive git command in `dir` for a node-pack install. Never
/// prompts: `GIT_TERMINAL_PROMPT=0` plus an empty credential helper list means
/// a renamed or deleted (now auth-walled) repo fails fast instead of opening a
/// credential window on every launch. Returns trimmed stdout.
async fn run_node_git(
    dir: &Path,
    args: &[&str],
    network_proxy: Option<&str>,
) -> Result<String, String> {
    let mut cmd = tokio_command_no_window("git");
    cmd.args([
        "-c",
        "credential.helper=",
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "filter.lfs.smudge=",
        "-c",
        "filter.lfs.process=",
        "-c",
        "filter.lfs.required=false",
    ])
    .arg("-C")
    .arg(dir)
    .args(args)
    .env("GIT_TERMINAL_PROMPT", "0")
    .env("GCM_INTERACTIVE", "never")
    .env("GIT_LFS_SKIP_SMUDGE", "1")
    .kill_on_drop(true);
    apply_network_proxy(&mut cmd, network_proxy);
    let output = tokio::time::timeout(NODE_GIT_TIMEOUT, cmd.output())
        .await
        .map_err(|_| {
            format!(
                "git {} timed out after {}s. Check the connection and network proxy, then retry.",
                args.first().copied().unwrap_or_default(),
                NODE_GIT_TIMEOUT.as_secs()
            )
        })?
        .map_err(|e| format!("git failed to start: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(command_output_excerpt(&output))
    }
}

/// Install `git_url` at commit `git_rev` into `target_dir`.
///
/// A depth-1 clone of the default branch cannot check out an arbitrary commit,
/// so this initialises an empty repo, fetches exactly `git_rev` (GitHub serves
/// reachable commits by SHA) and checks it out detached. Work happens in a
/// sibling staging directory that is only renamed into place once complete, so
/// an interrupted install never leaves a half-populated pack that the "already
/// installed" check would then skip forever.
async fn clone_custom_node(
    git_url: &str,
    git_rev: &str,
    target_dir: &Path,
    network_proxy: Option<&str>,
    source_subdir: Option<&str>,
) -> Result<(), String> {
    let parent = target_dir
        .parent()
        .ok_or_else(|| format!("Invalid custom node path '{}'", target_dir.display()))?;
    let staging = parent.join(format!(".mooshie-clone-{}", uuid::Uuid::new_v4()));

    let result = async {
        std::fs::create_dir_all(&staging)
            .map_err(|e| format!("cannot create '{}': {e}", staging.display()))?;
        run_node_git(&staging, &["init", "-q"], network_proxy).await?;
        run_node_git(
            &staging,
            &["remote", "add", "origin", git_url],
            network_proxy,
        )
        .await?;
        run_node_git(
            &staging,
            &["fetch", "--depth=1", "origin", git_rev],
            network_proxy,
        )
        .await?;
        run_node_git(
            &staging,
            &["checkout", "-q", "--detach", "FETCH_HEAD"],
            network_proxy,
        )
        .await?;
        let head = run_node_git(&staging, &["rev-parse", "HEAD"], network_proxy).await?;
        if !head.eq_ignore_ascii_case(git_rev) {
            return Err(format!("checked out {head}, expected {git_rev}"));
        }
        let source = source_subdir.map_or_else(|| staging.clone(), |subdir| staging.join(subdir));
        if source_subdir.is_some()
            && staging.join("LICENSE").is_file()
            && !source.join("LICENSE").is_file()
        {
            std::fs::copy(staging.join("LICENSE"), source.join("LICENSE"))
                .map_err(|e| format!("cannot preserve node package license: {e}"))?;
        }
        let _ = std::fs::write(source.join(".mooshie-rev"), format!("{head}\n"));
        std::fs::rename(&source, target_dir).map_err(|e| {
            format!(
                "cannot move the checkout into '{}': {e}",
                target_dir.display()
            )
        })
    }
    .await;

    // Only the uniquely named staging directory is ever removed.
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result.map_err(|e| format!("git install failed for {git_url} at {git_rev}: {e}"))
}

async fn install_requirements_if_needed(
    requirements: &Path,
    target_dir: &Path,
    venv_path: &str,
    network_proxy: Option<&str>,
    pip_index_url: Option<&str>,
    package_name: &str,
) -> Result<(), String> {
    let req_hash = file_sha256(requirements)?;
    let stamp_path = target_dir.join(".mooshieui-requirements.sha256");
    if std::fs::read_to_string(&stamp_path)
        .map(|s| s.trim() == req_hash)
        .unwrap_or(false)
    {
        return Ok(());
    }

    if venv_path.trim().is_empty() {
        return Err(format!(
            "Cannot install requirements for {}: ComfyUI venv_path is empty",
            package_name
        ));
    }

    log::info!(
        "Installing requirements for required custom node {}",
        package_name
    );

    let uv_path = find_uv_bin(venv_path).await;
    let use_uv = uv_path.is_some();
    let mut command = if let Some(uv_path) = uv_path {
        let mut command = tokio_command_no_window(uv_path);
        command
            .args(["pip", "install", "-r"])
            .arg(requirements)
            .env("VIRTUAL_ENV", venv_path);
        command
    } else {
        let mut command = tokio_command_no_window(resolve_pip_bin(venv_path));
        command.args(["install", "-r"]).arg(requirements);
        command
    };

    apply_pip_install_options(&mut command, use_uv, network_proxy, pip_index_url)?;
    let output = command
        .output()
        .await
        .map_err(|e| format!("Failed to install requirements for {}: {}", package_name, e))?;

    if !output.status.success() {
        return Err(format!(
            "Failed to install requirements for {}: {}",
            package_name,
            command_output_excerpt(&output)
        ));
    }

    std::fs::write(&stamp_path, req_hash).map_err(|e| {
        format!(
            "Failed to write requirements stamp for {} at '{}': {}",
            package_name,
            stamp_path.display(),
            e
        )
    })?;

    Ok(())
}

async fn find_uv_bin(venv_path: &str) -> Option<PathBuf> {
    let base = Path::new(venv_path)
        .parent()
        .unwrap_or(Path::new(venv_path));

    #[cfg(target_os = "windows")]
    let local_uv = base.join("bin").join("uv.exe");
    #[cfg(not(target_os = "windows"))]
    let local_uv = base.join("bin").join("uv");

    if local_uv.exists() {
        return Some(local_uv);
    }

    let global_uv = PathBuf::from("uv");
    let status = tokio_command_no_window(&global_uv)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;

    match status {
        Ok(status) if status.success() => Some(global_uv),
        _ => None,
    }
}

fn resolve_pip_bin(venv_path: &str) -> PathBuf {
    let venv_base = Path::new(venv_path);
    #[cfg(target_os = "windows")]
    {
        venv_base.join("Scripts").join("pip.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        venv_base.join("bin").join("pip")
    }
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| {
        format!(
            "Failed to read requirements file '{}': {}",
            path.display(),
            e
        )
    })?;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

fn command_output_excerpt(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    let lines: Vec<&str> = combined.lines().collect();
    let start = lines.len().saturating_sub(20);
    let excerpt = lines[start..].join("\n");
    if excerpt.trim().is_empty() {
        format!("process exited with {}", output.status)
    } else {
        excerpt
    }
}

async fn missing_required_controlnet_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<Vec<String>, String> {
    missing_packages_nodes(http_client, base_url, REQUIRED_CONTROLNET_PACKAGES).await
}

async fn missing_required_style_transfer_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<Vec<String>, String> {
    missing_packages_nodes(http_client, base_url, STYLE_TRANSFER_PACKAGES).await
}

async fn missing_required_gguf_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<Vec<String>, String> {
    missing_packages_nodes(http_client, base_url, GGUF_PACKAGES).await
}

async fn missing_packages_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
    packages: &[RequiredCustomNodePackage],
) -> Result<Vec<String>, String> {
    let mut missing = Vec::new();

    for package in packages {
        for node_class in package.verify_nodes {
            if !object_info_has_node_class(http_client, base_url, None, node_class).await? {
                missing.push(format!("{} ({})", node_class, package.name));
            }
        }
    }

    Ok(missing)
}

async fn missing_mooshie_nodes(
    http_client: &reqwest::Client,
    base_url: &str,
) -> Result<Vec<String>, String> {
    let mut missing = Vec::new();

    for node_class in REQUIRED_MOOSHIE_NODE_CLASSES {
        if !object_info_has_node_class(http_client, base_url, None, node_class).await? {
            missing.push((*node_class).to_string());
        }
    }

    Ok(missing)
}

async fn object_info_has_node_class(
    http_client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    node_class: &str,
) -> Result<bool, String> {
    let base_url = base_url.trim_end_matches('/');
    let url = format!("{}/object_info/{}", base_url, node_class);
    match super::gpu_manager::apply_bearer_auth(http_client.get(&url), auth_token)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => {
            let value = response
                .json::<serde_json::Value>()
                .await
                .map_err(|e| format!("Failed to parse object_info for {}: {}", node_class, e))?;
            Ok(value.get(node_class).is_some())
        }
        _ => Ok(false),
    }
}

/// Whether `/object_info/{node_class}` declares `input_name` in either its
/// required or optional section.
///
/// Returns false on any error rather than propagating one. The only caller uses
/// this to decide whether to set an optional input, and a probe that cannot
/// reach the server should degrade to omitting it, not to a failed generation.
pub async fn node_declares_input(
    http_client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    node_class: &str,
    input_name: &str,
) -> bool {
    let base_url = base_url.trim_end_matches('/');
    let url = format!("{}/object_info/{}", base_url, node_class);
    let Ok(response) = super::gpu_manager::apply_bearer_auth(http_client.get(&url), auth_token)
        .send()
        .await
    else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(value) = response.json::<serde_json::Value>().await else {
        return false;
    };
    let Some(input) = value.get(node_class).and_then(|n| n.get("input")) else {
        return false;
    };
    ["required", "optional"]
        .iter()
        .filter_map(|section| input.get(section))
        .any(|section| section.get(input_name).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_missing_mooshie_nodes_from_error() {
        let err = format_missing_mooshie_nodes_error(&[
            "MooshieSaveImage".to_string(),
            "ApplyTiledDiffusion".to_string(),
        ]);
        let parsed = parse_missing_nodes_from_error(&err);
        assert_eq!(parsed.len(), 2);
        assert!(parsed.contains(&"MooshieSaveImage".to_string()));
    }

    #[test]
    fn server_error_payload_mooshie_kind() {
        let err = format_missing_mooshie_nodes_error(&["MooshieSaveImage".to_string()]);
        let payload = server_error_payload(&err, 8188);
        assert_eq!(payload["kind"], "missing_mooshie_nodes");
        assert_eq!(payload["port"], 8188);
        assert!(payload["missing_nodes"].as_array().unwrap().len() == 1);
    }

    #[test]
    fn native_h3_node_class_matches_video_variant() {
        assert_eq!(
            required_h3_native_node_class("fl2va"),
            "MiniMaxH3ImageToVideo"
        );
        assert_eq!(
            required_h3_native_node_class("ref2va"),
            "MiniMaxH3ReferenceToVideo"
        );
        // Any other/unknown variant falls back to the ref2va node, matching
        // `templates::video::build`'s `else` branch (guarded upstream by
        // `validate_generation_params`, which rejects anything but the two
        // known variants before this is ever reached).
        assert_eq!(
            required_h3_native_node_class("unknown"),
            "MiniMaxH3ReferenceToVideo"
        );
    }

    #[test]
    fn server_error_payload_controlnet_kind() {
        let err = format!(
            "{}: CannyEdgePreprocessor. Check the ComfyUI log for custom-node import errors.",
            MISSING_CONTROLNET_NODES_MARKER
        );
        let payload = server_error_payload(&err, 8188);
        assert_eq!(payload["kind"], "missing_controlnet_nodes");
    }

    #[test]
    fn server_error_payload_crashed_kind() {
        let err = "ComfyUI process exited with exit code: 1";
        let payload = server_error_payload(err, 8188);
        assert_eq!(payload["kind"], "crashed");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn parse_netstat_listening_pid_exact_port() {
        use crate::comfyui::process::parse_netstat_listening_pid;

        let line = "  TCP    0.0.0.0:8188           0.0.0.0:0              LISTENING       4242";
        assert_eq!(parse_netstat_listening_pid(line, 8188), Some(4242));
        assert_eq!(parse_netstat_listening_pid(line, 18188), None);

        // Localized (German, Spanish) state column test cases
        let line_de = "  TCP    0.0.0.0:8188           0.0.0.0:0              ABHÖREN         4242";
        assert_eq!(parse_netstat_listening_pid(line_de, 8188), Some(4242));

        let line_es = "  TCP    0.0.0.0:8188           0.0.0.0:0              ESCUCHANDO      4242";
        assert_eq!(parse_netstat_listening_pid(line_es, 8188), Some(4242));

        // Established connection (foreign port is non-zero/non-asterisk) - should be ignored
        let line_est =
            "  TCP    127.0.0.1:8188         127.0.0.1:52132        ESTABLISHED     4242";
        assert_eq!(parse_netstat_listening_pid(line_est, 8188), None);
    }

    /// `templates/video.rs` sends a `metadata_json` input to `MooshieSaveVideo`.
    /// ComfyUI rejects a prompt that sets an input the node does not declare, so
    /// the two files have to agree and this is the only place that can check it.
    #[test]
    fn bundled_save_video_node_declares_metadata_json() {
        let start = MOOSHIE_NODES_INIT
            .find("class MooshieSaveVideo:")
            .expect("MooshieSaveVideo is bundled");
        let body = &MOOSHIE_NODES_INIT[start..];
        let end = body[1..]
            .find("\nclass ")
            .map(|i| i + 1)
            .unwrap_or(body.len());
        let class_source = &body[..end];

        assert!(
            class_source.contains("\"metadata_json\": (\"STRING\""),
            "MooshieSaveVideo must declare a metadata_json STRING input"
        );
        assert!(
            class_source.contains("metadata_json=\"\""),
            "save_video must default metadata_json so an older caller still works"
        );
    }

    /// `templates/face_detect.rs` builds a graph that sets exactly these four
    /// inputs and then reads the boxes back out of the node's `ui.text`
    /// payload. Same agreement problem as the test above, with the added
    /// wrinkle that the node must be an output node or ComfyUI prunes it from
    /// the graph and the history carries nothing.
    #[test]
    fn bundled_face_detect_node_matches_the_template() {
        let start = MOOSHIE_NODES_INIT
            .find("class MooshieFaceDetect:")
            .expect("MooshieFaceDetect is bundled");
        let body = &MOOSHIE_NODES_INIT[start..];
        let end = body[1..]
            .find("\nclass ")
            .map(|i| i + 1)
            .unwrap_or(body.len());
        let class_source = &body[..end];

        for input in ["image", "detector_model", "bbox_threshold", "max_faces"] {
            assert!(
                class_source.contains(&format!("\"{input}\":")),
                "MooshieFaceDetect must declare a {input} input"
            );
        }
        assert!(
            class_source.contains("OUTPUT_NODE = True"),
            "MooshieFaceDetect must be an output node or its result never reaches the history"
        );
        assert!(
            class_source.contains("\"ui\": {\"text\":"),
            "MooshieFaceDetect must report through ui.text, which is what Rust reads"
        );
    }

    fn all_node_packages() -> Vec<RequiredCustomNodePackage> {
        [
            STYLE_TRANSFER_PACKAGES,
            GGUF_PACKAGES,
            REQUIRED_CONTROLNET_PACKAGES,
            RIFE_PACKAGES,
            H3_TURBO_PACKAGES,
            H3_TEACACHE_PACKAGES,
            IPADAPTER_PLUS_PACKAGES,
            &architecture_packages(),
        ]
        .concat()
    }

    #[test]
    fn every_node_package_is_pinned_to_a_full_commit_sha() {
        for package in all_node_packages() {
            assert_eq!(package.git_rev.len(), 40, "{} rev", package.name);
            assert!(
                package
                    .git_rev
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{} rev must be a lowercase commit SHA",
                package.name
            );
            assert!(
                package.git_url.starts_with("https://github.com/")
                    || package.git_url.starts_with("https://huggingface.co/"),
                "{} git_url must be GitHub or HuggingFace",
                package.name
            );
        }
    }

    /// The Docker image pre-installs some of the same packs. Its pins must match
    /// or the server image and the desktop app run different third-party code.
    #[test]
    fn dockerfile_node_pins_match() {
        const DOCKERFILE: &str = include_str!("../../../deploy/Dockerfile");
        let packages = all_node_packages();
        let mut seen = 0;
        for line in DOCKERFILE.lines() {
            let Some(rest) = line.trim().strip_prefix("clone_pinned ") else {
                continue;
            };
            let mut parts = rest.split_whitespace();
            let (url, rev) = (parts.next().unwrap(), parts.next().unwrap());
            let package = packages
                .iter()
                .find(|p| p.git_url == url)
                .unwrap_or_else(|| panic!("Dockerfile installs unknown pack {url}"));
            assert_eq!(rev, package.git_rev, "Dockerfile pin for {url}");
            seen += 1;
        }
        assert!(seen >= 3, "expected the Dockerfile to pin its node packs");
        assert!(
            !DOCKERFILE.contains("git clone"),
            "Dockerfile must not clone node packs from an unpinned HEAD"
        );
    }

    /// The macOS release smoke test deploys the bundled nodes from its own file
    /// map. A file the app deploys but the map omits fails the import of the
    /// whole pack there (v2.3.13 shipped `gguf_compat.py` this way). Unlike the
    /// install.sh parity test this runs on every platform.
    #[test]
    fn smoke_test_deploys_every_bundled_node_file() {
        const NODES_RS: &str = include_str!("nodes.rs");
        const SMOKE_TEST: &str = include_str!("../../../scripts/comfyui-compat/smoke_test.py");
        const NEEDLE: &str = "include_str!(\"../../../comfyui-nodes/";
        let mut seen = 0;
        for (start, _) in NODES_RS.match_indices(NEEDLE) {
            let rest = &NODES_RS[start + NEEDLE.len()..];
            let file = &rest[..rest.find('"').unwrap()];
            // Package files may be mapped by a comprehension over their names:
            // f"comfyui-nodes/minimax_director/{name}" for name in ("LICENSE", ...).
            let listed = SMOKE_TEST.contains(&format!("\"comfyui-nodes/{file}\""))
                || file.split_once('/').is_some_and(|(dir, name)| {
                    SMOKE_TEST.contains(&format!("comfyui-nodes/{dir}/{{name}}"))
                        && SMOKE_TEST.contains(&format!("\"{name}\""))
                });
            assert!(
                listed,
                "scripts/comfyui-compat/smoke_test.py NODE_FILE_MAP is missing comfyui-nodes/{file}"
            );
            seen += 1;
        }
        assert!(seen >= 10, "expected nodes.rs to bundle the node files");
    }

    fn git_available() -> bool {
        std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn git_in(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// A throwaway upstream repo with one commit; returns (root, url, sha).
    fn local_upstream() -> (PathBuf, String, String) {
        let root = std::env::temp_dir().join(format!("mooshie-node-pin-{}", uuid::Uuid::new_v4()));
        let upstream = root.join("upstream");
        std::fs::create_dir_all(&upstream).unwrap();
        git_in(&upstream, &["init", "-q"]);
        std::fs::write(upstream.join("__init__.py"), "NODE_CLASS_MAPPINGS = {}\n").unwrap();
        git_in(&upstream, &["add", "__init__.py"]);
        git_in(&upstream, &["commit", "-q", "-m", "init"]);
        let sha = git_in(&upstream, &["rev-parse", "HEAD"]);
        // file:// (not a bare path) so --depth is honoured like a remote.
        let url = format!("file://{}", upstream.display()).replace('\\', "/");
        std::fs::create_dir_all(root.join("custom_nodes")).unwrap();
        (root, url, sha)
    }

    fn leftover_staging_dirs(custom_nodes: &Path) -> usize {
        std::fs::read_dir(custom_nodes)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".mooshie-clone-")
            })
            .count()
    }

    #[tokio::test]
    async fn clone_custom_node_checks_out_the_pinned_commit() {
        if !git_available() {
            return;
        }
        let (root, url, sha) = local_upstream();
        let target = root.join("custom_nodes").join("Pack");
        clone_custom_node(&url, &sha, &target, None, None)
            .await
            .unwrap();
        assert!(target.join("__init__.py").is_file());
        assert_eq!(git_in(&target, &["rev-parse", "HEAD"]), sha);
        assert_eq!(leftover_staging_dirs(&root.join("custom_nodes")), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn subtree_install_keeps_node_files_and_license_without_training_dependencies() {
        if !git_available() {
            return;
        }
        let (root, url, _) = local_upstream();
        let upstream = root.join("upstream");
        let nested = upstream.join("comfyui_nodes/snapref");
        std::fs::create_dir_all(nested.join("web")).unwrap();
        std::fs::write(nested.join("__init__.py"), "NODE_CLASS_MAPPINGS = {}\n").unwrap();
        std::fs::write(nested.join("web/snapref.js"), "// UI").unwrap();
        std::fs::write(upstream.join("LICENSE"), "upstream license").unwrap();
        std::fs::write(upstream.join("requirements.txt"), "training-only").unwrap();
        git_in(&upstream, &["add", "."]);
        git_in(&upstream, &["commit", "-q", "-m", "node subtree"]);
        let sha = git_in(&upstream, &["rev-parse", "HEAD"]);
        let target = root.join("custom_nodes/snapref");
        clone_custom_node(&url, &sha, &target, None, Some("comfyui_nodes/snapref"))
            .await
            .unwrap();
        assert!(target.join("__init__.py").is_file());
        assert!(target.join("web/snapref.js").is_file());
        assert_eq!(
            std::fs::read_to_string(target.join("LICENSE")).unwrap(),
            "upstream license"
        );
        assert!(!target.join("requirements.txt").exists());
        assert_eq!(leftover_staging_dirs(&root.join("custom_nodes")), 0);
        let missing = root.join("custom_nodes/missing");
        assert!(
            clone_custom_node(&url, &sha, &missing, None, Some("missing"))
                .await
                .is_err()
        );
        assert!(!missing.exists());
        assert_eq!(leftover_staging_dirs(&root.join("custom_nodes")), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn failed_pinned_clone_leaves_nothing_behind() {
        if !git_available() {
            return;
        }
        let (root, url, _) = local_upstream();
        let target = root.join("custom_nodes").join("Pack");
        let err = clone_custom_node(&url, &"0".repeat(40), &target, None, None)
            .await
            .unwrap_err();
        assert!(err.contains("git install failed"), "{err}");
        // No half-populated pack for the "already installed" check to trust.
        assert!(!target.exists());
        assert_eq!(leftover_staging_dirs(&root.join("custom_nodes")), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn clone_custom_node_preserves_subdir_license_and_stamps_rev() {
        if !git_available() {
            return;
        }
        let (root, url, _) = local_upstream();
        let upstream = root.join("upstream");
        let nested = upstream.join("comfyui");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("__init__.py"), "NODE_CLASS_MAPPINGS = {}\n").unwrap();
        std::fs::write(nested.join("LICENSE"), "subdir gpl license").unwrap();
        git_in(&upstream, &["add", "."]);
        git_in(&upstream, &["commit", "-q", "-m", "subdir license"]);
        let sha = git_in(&upstream, &["rev-parse", "HEAD"]);

        let target = root.join("custom_nodes/role_ref");
        clone_custom_node(&url, &sha, &target, None, Some("comfyui"))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(target.join("LICENSE")).unwrap(),
            "subdir gpl license"
        );
        assert_eq!(
            std::fs::read_to_string(target.join(".mooshie-rev"))
                .unwrap()
                .trim(),
            sha
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn ensure_custom_node_package_upgrades_stale_pin_and_keeps_matching_git_head() {
        if !git_available() {
            return;
        }
        let (root, url, sha1) = local_upstream();
        let custom_nodes = root.join("custom_nodes");
        let url_static: &'static str = Box::leak(url.into_boxed_str());
        let sha1_static: &'static str = Box::leak(sha1.clone().into_boxed_str());

        // (a) Full-repo install at matching .git/HEAD without .mooshie-rev gets stamped in place.
        let matching_target = custom_nodes.join("MatchPack");
        clone_custom_node(url_static, sha1_static, &matching_target, None, None)
            .await
            .unwrap();
        std::fs::remove_file(matching_target.join(".mooshie-rev")).unwrap();
        let matching_pkg = RequiredCustomNodePackage {
            name: "MatchPack",
            git_url: url_static,
            git_rev: sha1_static,
            source_subdir: None,
            verify_nodes: &[],
            requirements_file: "requirements.txt",
        };
        ensure_custom_node_package(&custom_nodes, "", None, None, matching_pkg)
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(matching_target.join(".mooshie-rev"))
                .unwrap()
                .trim(),
            sha1
        );

        // (b) Stale/unmarked subtree install is upgraded atomically to the new pinned SHA.
        let upstream = root.join("upstream");
        let nested = upstream.join("comfyui_nodes/snapref");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("__init__.py"), "VERSION = 2\n").unwrap();
        std::fs::write(upstream.join("LICENSE"), "apache").unwrap();
        git_in(&upstream, &["add", "."]);
        git_in(&upstream, &["commit", "-q", "-m", "v2"]);
        let sha2 = git_in(&upstream, &["rev-parse", "HEAD"]);
        let sha2_static: &'static str = Box::leak(sha2.clone().into_boxed_str());

        let stale_target = custom_nodes.join("snapref");
        std::fs::create_dir_all(&stale_target).unwrap();
        std::fs::write(stale_target.join("__init__.py"), "VERSION = 1\n").unwrap();
        let snapref_pkg = RequiredCustomNodePackage {
            name: "snapref",
            git_url: url_static,
            git_rev: sha2_static,
            source_subdir: Some("comfyui_nodes/snapref"),
            verify_nodes: &[],
            requirements_file: "requirements.txt",
        };
        ensure_custom_node_package(&custom_nodes, "", None, None, snapref_pkg)
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(stale_target.join("__init__.py"))
                .unwrap()
                .trim(),
            "VERSION = 2"
        );
        assert_eq!(
            std::fs::read_to_string(stale_target.join(".mooshie-rev"))
                .unwrap()
                .trim(),
            sha2
        );
        let leftovers = std::fs::read_dir(&custom_nodes)
            .unwrap()
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                let s = name.to_string_lossy();
                s.starts_with(".mooshie-clone-")
                    || s.starts_with(".mooshie-upgrade-")
                    || s.starts_with(".mooshie-backup-")
            })
            .count();
        assert_eq!(leftovers, 0);

        // (c) Failed upgrade (invalid SHA) preserves the existing install.
        let bad_pkg = RequiredCustomNodePackage {
            name: "snapref",
            git_url: url_static,
            git_rev: "0000000000000000000000000000000000000000",
            source_subdir: Some("comfyui_nodes/snapref"),
            verify_nodes: &[],
            requirements_file: "requirements.txt",
        };
        assert!(
            ensure_custom_node_package(&custom_nodes, "", None, None, bad_pkg)
                .await
                .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(stale_target.join("__init__.py"))
                .unwrap()
                .trim(),
            "VERSION = 2"
        );
        assert_eq!(
            std::fs::read_to_string(stale_target.join(".mooshie-rev"))
                .unwrap()
                .trim(),
            sha2
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod rife_pin_tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-rife-pin-{}-{}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_the_pinned_checkpoint_is_accepted() {
        assert!(check_rife_ckpt(RIFE_CKPT_BYTES, RIFE_CKPT_SHA256).is_ok());
        assert!(check_rife_ckpt(RIFE_CKPT_BYTES - 1, RIFE_CKPT_SHA256).is_err());
        let other = "0".repeat(64);
        let err = check_rife_ckpt(RIFE_CKPT_BYTES, &other).unwrap_err();
        assert!(err.contains("SHA-256"), "{err}");

        let dir = scratch_dir("pin");
        let path = dir.join(RIFE_CKPT_FILENAME);
        std::fs::write(&path, b"not the checkpoint").unwrap();
        assert!(!rife_ckpt_matches_pin(&path));
        assert!(!rife_ckpt_matches_pin(&dir.join("missing.pth")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Serve one GET with `announced` as Content-Length (or none) and `body_len` bytes.
    async fn serve_once(announced: Option<u64>, body_len: usize) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let length = announced
                    .map(|n| format!("Content-Length: {n}\r\n"))
                    .unwrap_or_default();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n{length}Connection: close\r\n\r\n"
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&vec![7u8; body_len]).await;
                let _ = socket.shutdown().await;
            }
        });
        format!("http://{addr}/{RIFE_CKPT_FILENAME}")
    }

    #[tokio::test]
    async fn oversized_mirrors_are_cut_off() {
        let dir = scratch_dir("oversized");
        let dest = dir.join(RIFE_CKPT_FILENAME);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let quiet = |_: &str, _: &str, _: bool| {};
        let too_big = RIFE_CKPT_BYTES as usize + 1;

        let announced = serve_once(Some(too_big as u64), 0).await;
        let err = download_rife_checkpoint_from(&client, &announced, &dest, &quiet)
            .await
            .unwrap_err();
        assert!(err.contains("announced"), "{err}");

        let unannounced = serve_once(None, too_big).await;
        let err = download_rife_checkpoint_from(&client, &unannounced, &dest, &quiet)
            .await
            .unwrap_err();
        assert!(err.contains("more than"), "{err}");

        // Right size, wrong bytes.
        let wrong = serve_once(Some(RIFE_CKPT_BYTES), RIFE_CKPT_BYTES as usize).await;
        let err = download_rife_checkpoint_from(&client, &wrong, &dest, &quiet)
            .await
            .unwrap_err();
        assert!(err.contains("SHA-256"), "{err}");

        assert!(!dest.exists() && !dest.with_extension("part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mooshie_nodes_detailers_use_resolution_preserving_resize() {
        assert!(super::MOOSHIE_NODES_INIT.contains("def _detailer_target_size("));
        assert!(super::MOOSHIE_NODES_INIT.contains("def _resize_bhwc("));
        assert!(super::MOOSHIE_NODES_INIT.contains("mode=\"area\""));
        assert!(super::MOOSHIE_NODES_INIT.contains("mode=\"bicubic\""));
    }
}

#[cfg(all(test, unix))]
mod install_script_tests {
    use super::ensure_mooshie_nodes;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    fn files_under(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files_under(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap().to_path_buf();
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }

    /// `comfyui-nodes/install.sh` (for external ComfyUI servers) must deploy
    /// exactly what the app deploys, or those servers fail the required-node
    /// check on connect.
    #[test]
    fn install_script_deploys_what_the_app_deploys() {
        let base =
            std::env::temp_dir().join(format!("mooshieui-install-script-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (app, script) = (base.join("app"), base.join("script"));
        for comfy in [&app, &script] {
            std::fs::create_dir_all(comfy.join("custom_nodes")).unwrap();
            std::fs::write(comfy.join("nodes.py"), b"").unwrap();
        }
        // A stale package-style flux2vae copy both installers must remove.
        std::fs::create_dir_all(script.join("custom_nodes/sdxl-flux2vae-comfyui-node")).unwrap();
        std::fs::write(
            script.join("custom_nodes/sdxl-flux2vae-comfyui-node/nodes.py"),
            b"old",
        )
        .unwrap();

        ensure_mooshie_nodes(app.to_str().unwrap()).unwrap();
        let installer = Path::new(env!("CARGO_MANIFEST_DIR")).join("../comfyui-nodes/install.sh");
        let output = std::process::Command::new("bash")
            .arg(&installer)
            .arg(&script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "install.sh failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let (mut expected, mut actual) = (BTreeMap::new(), BTreeMap::new());
        let app_nodes = app.join("custom_nodes");
        let script_nodes = script.join("custom_nodes");
        files_under(&app_nodes, &app_nodes, &mut expected);
        files_under(&script_nodes, &script_nodes, &mut actual);
        assert_eq!(
            expected.keys().collect::<Vec<_>>(),
            actual.keys().collect::<Vec<_>>()
        );
        for (path, bytes) in &expected {
            assert!(actual[path] == *bytes, "{} differs", path.display());
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// Check the simple-node signature as older SnapRef releases only accept two pictures.
pub async fn verify_snapref_for_generation(
    client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    params: &GenerationParams,
) -> Result<(), String> {
    if !crate::templates::style_ref::snapref_active(params) {
        return Ok(());
    }
    let info: serde_json::Value = super::gpu_manager::apply_bearer_auth(
        client.get(format!("{base_url}/object_info/SnapRefSimple")),
        auth_token,
    )
    .send()
    .await
    .map_err(|e| e.to_string())?
    .error_for_status()
    .map_err(|e| e.to_string())?
    .json()
    .await
    .map_err(|e| e.to_string())?;
    let needs_v3 =
        params.snapref_two_characters || matches!(params.snapref_mode.as_str(), "Style" | "Mix");
    let mut inputs = vec![
        "reference".to_string(),
        "strength".to_string(),
        "mode".to_string(),
        "fidelity".to_string(),
        "reference_8".to_string(),
        "strength_8".to_string(),
    ];
    if needs_v3 {
        inputs.push("two_characters".to_string());
        inputs.push("mix_roles".to_string());
    }
    if crate::commands::api::node_info_matches(&info, "SnapRefSimple", Some(&inputs)) {
        return Ok(());
    }
    if needs_v3 {
        Err("SnapRef v3 modes (Style, Mix, Two characters) require the updated SnapRefSimple node. Restart managed ComfyUI, or update custom_nodes/snapref on the remote server and restart it.".into())
    } else {
        Err("SnapRef needs the current SnapRefSimple node with eight-reference support. Restart managed ComfyUI, or update custom_nodes/snapref on the remote server and restart it.".into())
    }
}

/// Check that the Anima Role Ref KV custom node (`AnimaRoleRefKVApply`) is loaded.
pub async fn verify_role_ref_kv_for_generation(
    client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    params: &GenerationParams,
) -> Result<(), String> {
    if !crate::templates::style_ref::role_ref_kv_active(params) {
        return Ok(());
    }
    let info: serde_json::Value = super::gpu_manager::apply_bearer_auth(
        client.get(format!("{base_url}/object_info/AnimaRoleRefKVApply")),
        auth_token,
    )
    .send()
    .await
    .map_err(|e| e.to_string())?
    .error_for_status()
    .map_err(|e| e.to_string())?
    .json()
    .await
    .map_err(|e| e.to_string())?;
    let inputs = ["adapter", "image", "pose_image", "strength", "backend"].map(String::from);
    if crate::commands::api::node_info_matches(&info, "AnimaRoleRefKVApply", Some(&inputs)) {
        return Ok(());
    }
    Err("Anima Role Ref KV requires the anima_role_ref_kv custom node (AnimaRoleRefKVApply). Restart managed ComfyUI, or install custom_nodes/anima_role_ref_kv on the remote server and restart it.".into())
}

/// Before generating with ControlNet, verify ComfyUI loaded the required loader/apply
/// nodes and any requested preprocessor nodes across all active ControlNet layers.
pub async fn verify_controlnet_nodes_for_generation(
    client: &reqwest::Client,
    base_url: &str,
    auth_token: Option<&str>,
    params: &GenerationParams,
) -> Result<(), String> {
    let active = crate::templates::controlnet::active_controlnets(params);
    if active.is_empty() {
        return Ok(());
    }
    let core_classes: &[&str] = if params.model_architecture == "anima" {
        &["ModelPatchLoader", "AnimaLLLiteApply"]
    } else {
        &["ControlNetLoader", "ControlNetApplyAdvanced"]
    };
    for class in core_classes {
        if !object_info_has_node_class(client, base_url, auth_token, class).await? {
            return Err(format!(
                "ControlNet requires ComfyUI node '{class}', which is not loaded. Restart ComfyUI or update your ComfyUI server."
            ));
        }
    }
    let mut checked = std::collections::HashSet::new();
    for cn in active {
        let Some(prep) = cn.preprocessor.as_deref().map(str::trim) else {
            continue;
        };
        if prep.is_empty() || prep.eq_ignore_ascii_case("none") || !checked.insert(prep) {
            continue;
        }
        if !object_info_has_node_class(client, base_url, auth_token, prep).await? {
            return Err(format!(
                "ControlNet preprocessor '{prep}' is not loaded. Install comfyui_controlnet_aux (or switch the preprocessor to None) and restart ComfyUI."
            ));
        }
    }
    Ok(())
}

/// Verify ComfyUI v0.50.0 nodes and resolve installed Kandinsky ImageSR 2.0
/// diffusion model + Flux.1 VAE (`ae.safetensors`) when `kandinsky_sr` is active.
pub async fn verify_kandinsky_sr_for_generation(
    state: &crate::state::AppState,
    worker_id: Option<u32>,
    params: &mut GenerationParams,
) -> Result<(), String> {
    let required = crate::templates::upscale::required_upscale_nodes(params);
    if required.is_empty() {
        return Ok(());
    }
    let (base_url, auth_token) = state
        .endpoint_for_worker(worker_id)
        .await
        .map_err(|e| e.to_string())?;
    for class in required {
        if !object_info_has_node_class(&state.http_client, &base_url, auth_token.as_deref(), class)
            .await?
        {
            return Err(format!(
                "Kandinsky ImageSR 2.0 requires ComfyUI v0.50.0 or newer (missing node '{class}'). Update ComfyUI or choose another upscale method."
            ));
        }
    }

    let diffusion_models = state
        .get_models_list_for_worker("diffusion_models", worker_id)
        .await
        .map_err(|e| format!("Could not check diffusion models on ComfyUI: {e}"))?;
    let selected_unet = params
        .upscale_model
        .as_deref()
        .filter(|m| crate::templates::upscale::is_kandinsky_sr_unet(m))
        .and_then(|wanted| {
            diffusion_models
                .iter()
                .find(|m| m.eq_ignore_ascii_case(wanted))
                .cloned()
        })
        .or_else(|| crate::templates::upscale::resolve_kandinsky_sr_unet(&diffusion_models))
        .ok_or_else(|| {
            format!(
                "Kandinsky ImageSR 2.0 requires {} in diffusion_models/. Download it from the Upscale panel first.",
                crate::templates::upscale::KANDINSKY_SR_UNET_FILE
            )
        })?;
    params.upscale_model = Some(selected_unet);

    let vaes = state
        .get_models_list_for_worker("vae", worker_id)
        .await
        .map_err(|e| format!("Could not check VAE models on ComfyUI: {e}"))?;
    let resolved_vae =
        crate::templates::upscale::resolve_kandinsky_sr_vae(&vaes).ok_or_else(|| {
            format!(
                "Kandinsky ImageSR 2.0 requires {} in vae/. Download it from the Upscale panel first.",
                crate::templates::upscale::KANDINSKY_SR_VAE_FILE
            )
        })?;
    params.architecture_files.insert(
        crate::templates::upscale::KANDINSKY_SR_VAE_SLOT.to_string(),
        resolved_vae,
    );

    Ok(())
}

#[cfg(test)]
mod pan2_node_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pan2_required_core_nodes_handles_plain_gguf_and_sparse() {
        let mut plain: GenerationParams = serde_json::from_value(json!({
            "mode": "video",
            "positive_prompt": "a train",
            "negative_prompt": "",
            "checkpoint": "",
            "loras": [],
            "sampler_name": "euler",
            "scheduler": "simple",
            "steps": 8,
            "cfg": 1.0,
            "seed": "43",
            "width": 0,
            "height": 0,
            "batch_size": 1,
            "denoise": 1.0,
            "upscale_enabled": false,
            "upscale_method": "latent",
            "upscale_scale": 1.0,
            "upscale_denoise": 0.5,
            "upscale_steps": 10,
            "upscale_tile_size": 1024,
            "upscale_tiling": false,
            "video_engine": "pan2",
            "video_diffusion_model": "fastpan2_int8_convrot.safetensors",
            "video_clip_model": "qwen3.5_9b_int8_convrot.safetensors",
            "video_vae_model": "wan2.2_vae.safetensors"
        }))
        .unwrap();
        assert_eq!(
            required_video_core_nodes(&plain),
            vec!["Wan22ImageToVideoLatent", "CreateVideo", "MooshieSaveVideo"]
        );

        plain.video_diffusion_model = Some("fastpan2.gguf".into());
        plain.video_clip_model = Some("qwen3.5_9b.gguf".into());
        plain.sparse_attention = "vsa".into();
        assert_eq!(
            required_video_core_nodes(&plain),
            vec![
                "Wan22ImageToVideoLatent",
                "CreateVideo",
                "MooshieSaveVideo",
                "UnetLoaderGGUF",
                "CLIPLoaderGGUF",
                "BlockSparseAttention",
            ]
        );
    }

    #[test]
    fn clip_loader_supports_type_accepts_legacy_and_v3_combo_schemas() {
        let legacy = json!({
            "CLIPLoader": {
                "input": {
                    "required": {
                        "type": [["wan", "ltxv", "pan2"], {}]
                    }
                }
            }
        });
        assert!(clip_loader_supports_type(&legacy, "CLIPLoader", "pan2"));
        assert!(!clip_loader_supports_type(
            &legacy,
            "CLIPLoaderGGUF",
            "pan2"
        ));

        let v3_combo = json!({
            "CLIPLoaderGGUF": {
                "input": {
                    "required": {
                        "type": ["COMBO", {"options": ["wan", "ltxv", "pan2"]}]
                    }
                }
            }
        });
        assert!(clip_loader_supports_type(
            &v3_combo,
            "CLIPLoaderGGUF",
            "pan2"
        ));
        assert!(!clip_loader_supports_type(
            &v3_combo,
            "CLIPLoaderGGUF",
            "missing"
        ));

        let old_legacy = json!({
            "CLIPLoader": {
                "input": {
                    "required": {
                        "type": [["wan", "ltxv"], {}]
                    }
                }
            }
        });
        assert!(!clip_loader_supports_type(
            &old_legacy,
            "CLIPLoader",
            "pan2"
        ));
    }
}
