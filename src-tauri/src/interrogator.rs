use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use ort::session::Session;
use serde::{Deserialize, Serialize};
#[cfg(feature = "desktop")]
use tauri::{AppHandle, Emitter};

use crate::config;
use crate::error::AppError;
use crate::interrogator_families::{
    parse_camie_v2_metadata, parse_oppaioracle_csv, parse_pixai_v1_tags_json,
    partition_probabilities, preprocess_animetimm, preprocess_camie_v2, preprocess_oppaioracle,
    preprocess_pixai_v09, preprocess_pixai_v10, preprocess_wd_v3, sigmoid, AnimetimmPreprocess,
};
#[cfg(feature = "desktop")]
use crate::setup::DownloadProgress;

/// ONNX Runtime version matching ort-sys 2.0.0-rc.15 pre-built binaries.
const ORT_VERSION: &str = "1.24.2";

#[cfg(target_os = "linux")]
const ORT_LIB_NAME: &str = "libonnxruntime.so";
#[cfg(target_os = "macos")]
const ORT_LIB_NAME: &str = "libonnxruntime.dylib";
#[cfg(target_os = "windows")]
const ORT_LIB_NAME: &str = "onnxruntime.dll";

pub const MODEL_FILENAME: &str = "model.onnx";
pub const TAGS_FILENAME: &str = "selected_tags.csv";

/// The tagger MooshieUI used before the model picker existed. Installs that
/// predate the picker keep their files under this id (see `migrate_legacy_layout`).
pub const DEFAULT_INTERROGATOR_MODEL: &str = "wd-eva02-large-tagger-v3";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaggerFamily {
    WdV3Onnx,
    PixaiV09Onnx,
    PixaiV10Onnx,
    AnimetimmOnnx,
    CamieV2Onnx,
    OppaiOracleOnnx,
    Wd14SafetensorsPy,
    AnimetimmPy,
}

impl TaggerFamily {
    pub const fn is_python(self) -> bool {
        matches!(self, Self::Wd14SafetensorsPy | Self::AnimetimmPy)
    }

    pub const fn python_family_key(self) -> Option<&'static str> {
        match self {
            Self::Wd14SafetensorsPy => Some("wd14_st"),
            Self::AnimetimmPy => Some("animetimm"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CategoryThresholds {
    pub general: f32,
    pub character: f32,
    pub copyright: f32,
    pub artist: f32,
    pub meta: f32,
    pub rating: f32,
}

impl CategoryThresholds {
    pub const fn wd_default() -> Self {
        Self {
            general: 0.35,
            character: 0.85,
            copyright: 0.35,
            artist: 0.35,
            meta: 0.35,
            rating: 0.0,
        }
    }

    pub const fn floor(floor: f32) -> Self {
        Self {
            general: floor,
            character: floor,
            copyright: floor,
            artist: floor,
            meta: floor,
            rating: 0.0,
        }
    }
}

impl Default for CategoryThresholds {
    fn default() -> Self {
        Self::wd_default()
    }
}

const CATS_WD: &[&str] = &["general", "character", "rating"];
const CATS_PIXAI_V09: &[&str] = &["general", "character"];
const CATS_PIXAI_V10: &[&str] = &[
    "general",
    "character",
    "copyright",
    "artist",
    "meta",
    "rating",
];
const CATS_CAMIE: &[&str] = &["general", "character", "copyright", "meta", "rating"];
const CATS_OPPAI: &[&str] = &[
    "general",
    "character",
    "copyright",
    "artist",
    "meta",
    "rating",
];

const FILES_WD: &[&str] = &["model.onnx", "selected_tags.csv"];
const FILES_PIXAI_V10: &[&str] = &["model.onnx", "model.onnx.data", "tags.json"];
const FILES_ANIMETIMM_ONNX: &[&str] = &["model.onnx", "selected_tags.csv", "preprocess.json"];
const FILES_CAMIE: &[&str] = &["camie-tagger-v2.onnx", "camie-tagger-v2-metadata.json"];
const FILES_WD_CANARY_PY: &[&str] = &["model.safetensors", "config.json", "selected_tags.csv"];
const FILES_ANIMETIMM_PY: &[&str] = &[
    "model.safetensors",
    "config.json",
    "preprocess.json",
    "selected_tags.csv",
];

/// A built-in tagger the user can pick in the Tagger tab or Settings.
#[derive(Debug, Clone, Serialize)]
pub struct InterrogatorModelInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub description: &'static str,
    pub family: TaggerFamily,
    pub repo: &'static str,
    pub files: &'static [&'static str],
    /// Total download size across required files, shown before download.
    pub size_bytes: u64,
    pub input_size: u32,
    pub recommended: bool,
    pub requires_python: bool,
    pub default_thresholds: CategoryThresholds,
    pub supported_categories: &'static [&'static str],
    pub license_note: Option<&'static str>,
}

/// The first entry is the default and the fallback for unknown ids.
pub const INTERROGATOR_MODELS: &[InterrogatorModelInfo] = &[
    InterrogatorModelInfo {
        id: "wd-eva02-large-tagger-v3",
        label: "WD EVA02 Large v3",
        group: "wdtagger",
        description: "Balanced accuracy across anime illustrations",
        family: TaggerFamily::WdV3Onnx,
        repo: "SmilingWolf/wd-eva02-large-tagger-v3",
        files: FILES_WD,
        size_bytes: 1_260_435_999,
        input_size: 448,
        recommended: true,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "wd-vit-large-tagger-v3",
        label: "WD ViT Large v3",
        group: "wdtagger",
        description: "Strong general ViT v3 backbone",
        family: TaggerFamily::WdV3Onnx,
        repo: "SmilingWolf/wd-vit-large-tagger-v3",
        files: FILES_WD,
        size_bytes: 1_260_645_673,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "wd-swinv2-tagger-v3",
        label: "WD SwinV2 v3",
        group: "wdtagger",
        description: "Fast and balanced SwinV2 WD tagger",
        family: TaggerFamily::WdV3Onnx,
        repo: "SmilingWolf/wd-swinv2-tagger-v3",
        files: FILES_WD,
        size_bytes: 467_460_978,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "wd-convnext-tagger-v3",
        label: "WD ConvNeXt v3",
        group: "wdtagger",
        description: "Lightweight convolutional WD v3 tagger",
        family: TaggerFamily::WdV3Onnx,
        repo: "SmilingWolf/wd-convnext-tagger-v3",
        files: FILES_WD,
        size_bytes: 394_990_732,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "wd-vit-tagger-v3",
        label: "WD ViT v3",
        group: "wdtagger",
        description: "Compact ViT WD v3 tagger",
        family: TaggerFamily::WdV3Onnx,
        repo: "SmilingWolf/wd-vit-tagger-v3",
        files: FILES_WD,
        size_bytes: 378_536_310,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "wd-eva02-canary-2026",
        label: "EVA02 Canary (2026)",
        group: "wdtagger",
        description: "WD EVA02 updated to 2026 Danbooru tags",
        family: TaggerFamily::Wd14SafetensorsPy,
        repo: "ashen-sensored/wd-eva02-tagger-2026-canary",
        files: FILES_WD_CANARY_PY,
        size_bytes: 1_284_273_621,
        input_size: 448,
        recommended: true,
        requires_python: true,
        default_thresholds: CategoryThresholds {
            general: 0.55,
            character: 0.80,
            copyright: 0.55,
            artist: 0.55,
            meta: 0.55,
            rating: 0.0,
        },
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "pixai-v0.9",
        label: "PixAI v0.9",
        group: "wdtagger",
        description: "EVA02 fine-tune with 13,461 general & character tags",
        family: TaggerFamily::PixaiV09Onnx,
        repo: "deepghs/pixai-tagger-v0.9-onnx",
        files: FILES_WD,
        size_bytes: 1_271_962_722,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_PIXAI_V09,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "pixai-v1.0",
        label: "PixAI v1.0",
        group: "wdtagger",
        description: "SAM3-based tagger with 30,877 tags across six categories",
        family: TaggerFamily::PixaiV10Onnx,
        repo: "noaione/pixai-tagger-v1.0-onnx",
        files: FILES_PIXAI_V10,
        size_bytes: 1_958_572_964,
        input_size: 1008,
        recommended: true,
        requires_python: false,
        default_thresholds: CategoryThresholds {
            general: 0.17,
            character: 0.27,
            copyright: 0.24,
            artist: 0.15,
            meta: 0.17,
            rating: 0.41,
        },
        supported_categories: CATS_PIXAI_V10,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "animetimm-mobilenetv4",
        label: "Animetimm MobileNetV4",
        group: "animetimm",
        description: "Ultra-fast compact dbv4 tagger",
        family: TaggerFamily::AnimetimmOnnx,
        repo: "Mooshie/mobilenetv4_conv_aa_large.dbv4-full",
        files: FILES_ANIMETIMM_ONNX,
        size_bytes: 192_517_631,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "animetimm-swinv2-base",
        label: "Animetimm SwinV2 Base",
        group: "animetimm",
        description: "Fast SwinV2 dbv4 tagger",
        family: TaggerFamily::AnimetimmOnnx,
        repo: "Mooshie/swinv2_base_window8_256.dbv4-full",
        files: FILES_ANIMETIMM_ONNX,
        size_bytes: 473_332_079,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "animetimm-caformer-b36",
        label: "Animetimm CAFormer B36",
        group: "animetimm",
        description: "Balanced hybrid CNN/Transformer dbv4 tagger",
        family: TaggerFamily::AnimetimmOnnx,
        repo: "Mooshie/caformer_b36.dbv4-full",
        files: FILES_ANIMETIMM_ONNX,
        size_bytes: 540_374_321,
        input_size: 384,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "animetimm-eva02-large",
        label: "Animetimm EVA02 Large",
        group: "animetimm",
        description: "High-accuracy EVA02 dbv4 tagger",
        family: TaggerFamily::AnimetimmOnnx,
        repo: "Mooshie/eva02_large_patch14_448.dbv4-full",
        files: FILES_ANIMETIMM_ONNX,
        size_bytes: 1_272_233_889,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "animetimm-convnextv2-huge",
        label: "Animetimm ConvNeXtV2 Huge",
        group: "animetimm",
        description: "Flagship dbv4 tagger (runs via PyTorch GPU venv)",
        family: TaggerFamily::AnimetimmPy,
        repo: "Mooshie/convnextv2_huge.dbv4-full",
        files: FILES_ANIMETIMM_PY,
        size_bytes: 2_774_172_094,
        input_size: 512,
        recommended: true,
        requires_python: true,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_WD,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "camie-v2",
        label: "Camie v2",
        group: "camie",
        description: "70,527 Danbooru tags with refined multi-head predictions",
        family: TaggerFamily::CamieV2Onnx,
        repo: "Camais03/camie-tagger-v2",
        files: FILES_CAMIE,
        size_bytes: 796_755_507,
        input_size: 512,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: CATS_CAMIE,
        license_note: None,
    },
    InterrogatorModelInfo {
        id: "oppaioracle-x1.1",
        label: "OppaiOracle X1.1",
        group: "oppaioracle",
        description: "Experimental ViT trained from scratch (~15k tags, aspect-preserving)",
        family: TaggerFamily::OppaiOracleOnnx,
        repo: "Grio43/OppaiOracle-experimental-X1.1",
        files: FILES_WD,
        size_bytes: 592_830_663,
        input_size: 448,
        recommended: false,
        requires_python: false,
        default_thresholds: CategoryThresholds {
            general: 0.71,
            character: 0.71,
            copyright: 0.71,
            artist: 0.71,
            meta: 0.71,
            rating: 0.0,
        },
        supported_categories: CATS_OPPAI,
        license_note: Some("Educational Use Only (non-commercial, attribution required)"),
    },
];

/// A registry entry plus whether its files are already on disk.
#[derive(Debug, Clone, Serialize)]
pub struct InterrogatorModelStatus {
    pub id: String,
    pub label: String,
    pub group: String,
    pub description: String,
    pub repo: Option<String>,
    pub size_bytes: u64,
    pub input_size: u32,
    pub downloaded: bool,
    pub is_custom: bool,
    /// The Kaloscope artist detector: listed so Settings can show and delete
    /// its download, but never offered as a general tagger in the model picker.
    pub is_artist_detector: bool,
    pub recommended: bool,
    pub requires_python: bool,
    pub default_thresholds: CategoryThresholds,
    pub supported_categories: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_note: Option<String>,
}

/// Status of every selectable model (built-in + custom), given the root that
/// holds the per-model subdirectories.
pub fn model_statuses_with_custom(
    root_dir: &std::path::Path,
    custom_models: &[config::CustomInterrogatorModel],
) -> Vec<InterrogatorModelStatus> {
    let mut statuses: Vec<InterrogatorModelStatus> = INTERROGATOR_MODELS
        .iter()
        .map(|info| InterrogatorModelStatus {
            id: info.id.to_string(),
            label: info.label.to_string(),
            group: info.group.to_string(),
            description: info.description.to_string(),
            repo: Some(info.repo.to_string()),
            size_bytes: info.size_bytes,
            input_size: info.input_size,
            downloaded: is_builtin_model_downloaded_at(&root_dir.join(info.id), info),
            is_custom: false,
            is_artist_detector: false,
            recommended: info.recommended,
            requires_python: info.requires_python,
            default_thresholds: info.default_thresholds,
            supported_categories: info
                .supported_categories
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            license_note: info.license_note.map(|s| s.to_string()),
        })
        .collect();
    for custom in custom_models {
        statuses.push(InterrogatorModelStatus {
            id: custom.id.clone(),
            label: custom.label.clone(),
            group: "custom".to_string(),
            description: "Local custom WD v3 ONNX tagger".to_string(),
            repo: None,
            size_bytes: 0,
            input_size: 0,
            downloaded: is_model_downloaded_at(&std::path::PathBuf::from(&custom.path)),
            is_custom: true,
            is_artist_detector: false,
            recommended: false,
            requires_python: false,
            default_thresholds: CategoryThresholds::wd_default(),
            supported_categories: CATS_WD.iter().map(|s| (*s).to_string()).collect(),
            license_note: None,
        });
    }
    statuses.push(InterrogatorModelStatus {
        id: crate::kaloscope::MODEL_ID.to_string(),
        label: crate::kaloscope::MODEL_LABEL.to_string(),
        group: "artist".to_string(),
        description: "DINOv3 44,129-artist similarity classifier".to_string(),
        repo: Some(crate::kaloscope::REPO.to_string()),
        size_bytes: crate::kaloscope::MODEL_SIZE_BYTES,
        input_size: crate::kaloscope::INPUT_SIZE,
        downloaded: crate::kaloscope::is_downloaded_at(root_dir),
        is_custom: false,
        is_artist_detector: true,
        recommended: true,
        requires_python: false,
        default_thresholds: CategoryThresholds::wd_default(),
        supported_categories: vec!["artist".to_string()],
        license_note: Some("Meta DINOv3 License".to_string()),
    });
    statuses
}

/// Look up a built-in model by id. Returns an error for unknown ids so the
/// caller gets a clear message instead of silently running the wrong model.
pub fn find_model(id: &str) -> Result<&'static InterrogatorModelInfo, AppError> {
    INTERROGATOR_MODELS
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| {
            AppError::InterrogatorError(format!(
                "Unknown interrogator model id '{}'. Register it first with add_custom_interrogator_model or choose a built-in model.",
                id
            ))
        })
}

/// Resolve the file-system directory for a model id.
/// Custom models are checked first; built-in models resolve to root_dir/id.
pub fn resolve_model_dir(
    id: &str,
    root_dir: &std::path::Path,
    custom_models: &[config::CustomInterrogatorModel],
) -> Result<PathBuf, AppError> {
    if let Some(custom) = custom_models.iter().find(|m| m.id == id) {
        return Ok(PathBuf::from(&custom.path));
    }
    let info = find_model(id)?;
    Ok(root_dir.join(info.id))
}

fn file_url(info: &InterrogatorModelInfo, filename: &str) -> String {
    format!(
        "https://huggingface.co/{}/resolve/main/{}",
        info.repo, filename
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagResult {
    pub name: String,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterrogationResult {
    pub character_tags: Vec<TagResult>,
    pub artist_tags: Vec<TagResult>,
    pub general_tags: Vec<TagResult>,
    pub copyright_tags: Vec<TagResult>,
    #[serde(default)]
    pub meta_tags: Vec<TagResult>,
    pub rating_tags: Vec<TagResult>,
    /// Reaches the interrogated image in `AppState::interrogate_frames`, so
    /// the prompt assistant can describe it without the client sending it
    /// again. Set by the command layer after a successful run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_token: Option<String>,
    /// Set when Kaloscope ran, so the results can say it found nothing
    /// instead of leaving no trace. Absent when artist detection is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_detection: Option<ArtistDetection>,
}

/// What the Kaloscope pass saw beyond the artists it added to `artist_tags`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistDetection {
    /// The threshold the run used (0-1).
    pub threshold: f32,
    /// Kaloscope's best guesses that fell under `threshold`, highest first.
    /// Offered unticked, since one image often spreads its score thin.
    pub below_threshold: Vec<TagResult>,
}

#[derive(Debug, Clone)]
pub struct TagDef {
    pub name: String,
    pub category: u8,
}

pub struct InterrogatorState {
    session: Option<Session>,
    tag_list: Vec<TagDef>,
    /// Holds the shared ONNX Runtime library plus one subdirectory per model.
    root_dir: PathBuf,
    model_id: String,
    /// Active family (`WdV3Onnx` for custom models).
    active_family: TaggerFamily,
    /// Parsed `preprocess.json["test"]` when `active_family == AnimetimmOnnx`.
    animetimm_preprocess: Option<AnimetimmPreprocess>,
    /// The directory holding the active model's files.
    active_model_dir: PathBuf,
    /// Spatial size detected from the ONNX graph or registry at load time.
    input_size: u32,
    /// Optional Kaloscope artist pass; its files live in root_dir/kaloscope-3.
    artist: crate::kaloscope::ArtistDetector,
}

impl Default for InterrogatorState {
    fn default() -> Self {
        Self::new()
    }
}

impl InterrogatorState {
    pub fn new() -> Self {
        let root_dir = default_ort_root_dir();
        migrate_legacy_layout(&root_dir);
        let default_dir = root_dir.join(DEFAULT_INTERROGATOR_MODEL);
        Self {
            session: None,
            tag_list: Vec::new(),
            root_dir,
            model_id: DEFAULT_INTERROGATOR_MODEL.to_string(),
            active_family: TaggerFamily::WdV3Onnx,
            animetimm_preprocess: None,
            active_model_dir: default_dir,
            input_size: 448,
            artist: crate::kaloscope::ArtistDetector::default(),
        }
    }

    /// The directory holding the shared ONNX Runtime library and the per-model
    /// subdirectories. Callers clone this so they can run downloads without
    /// holding the interrogator lock across I/O.
    pub fn root_dir(&self) -> PathBuf {
        self.root_dir.clone()
    }

    /// The directory holding the selected model's ONNX and tag files.
    pub fn model_dir(&self) -> PathBuf {
        self.active_model_dir.clone()
    }

    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    pub fn active_family(&self) -> TaggerFamily {
        self.active_family
    }

    /// Select the active tagger and its on-disk directory. Switching drops the
    /// cached session and tag list so the next `load_session` picks up the new
    /// model. Call `resolve_model_dir` to compute `dir` before calling this.
    pub fn set_model(&mut self, id: &str, dir: PathBuf) {
        if id != self.model_id || dir != self.active_model_dir {
            self.session = None;
            self.tag_list = Vec::new();
            self.animetimm_preprocess = None;
            let info = find_model(id).ok();
            self.active_family = info.map(|m| m.family).unwrap_or(TaggerFamily::WdV3Onnx);
            self.input_size = info.map(|m| m.input_size).unwrap_or(448);
            self.model_id = id.to_string();
            self.active_model_dir = dir;
        }
    }

    /// Drop the cached session and tag list without changing the selection.
    pub fn unload_session(&mut self) {
        self.session = None;
        self.tag_list = Vec::new();
        self.animetimm_preprocess = None;
    }

    /// Drop both the tagger session and the Kaloscope artist detector.
    pub fn unload_all(&mut self) {
        self.unload_session();
        self.artist.unload();
    }

    fn model_path(&self) -> PathBuf {
        match self.active_family {
            TaggerFamily::CamieV2Onnx => self.model_dir().join("camie-tagger-v2.onnx"),
            _ => model_path_in(&self.model_dir()),
        }
    }

    fn tags_path(&self) -> PathBuf {
        match self.active_family {
            TaggerFamily::PixaiV10Onnx => self.model_dir().join("tags.json"),
            TaggerFamily::CamieV2Onnx => self.model_dir().join("camie-tagger-v2-metadata.json"),
            _ => tags_path_in(&self.model_dir()),
        }
    }

    pub fn is_model_downloaded(&self) -> bool {
        if let Ok(info) = find_model(&self.model_id) {
            is_builtin_model_downloaded_at(&self.model_dir(), info)
        } else {
            is_model_downloaded_at(&self.model_dir())
        }
    }

    pub fn ort_library_path(&self) -> PathBuf {
        ort_library_path_in(&self.root_dir)
    }

    pub fn is_ort_library_present(&self) -> bool {
        is_ort_library_present_at(&self.root_dir)
    }

    /// True when a run would have to load something first: the tagger, or the
    /// artist detector when `detect_artists` is set.
    pub fn needs_load(&self, detect_artists: bool) -> bool {
        let tagger_needs = !self.active_family.is_python() && self.session.is_none();
        tagger_needs || (detect_artists && !self.artist.is_loaded())
    }

    /// Ensure the Kaloscope artist detector is loaded and return top `top_k` artists.
    pub fn detect_artists_only(
        &mut self,
        image_bytes: &[u8],
        top_k: usize,
        min_prob: f32,
    ) -> Result<Vec<TagResult>, AppError> {
        let img = image::load_from_memory(image_bytes)
            .map_err(|e| AppError::InterrogatorError(format!("Failed to decode image: {}", e)))?;
        if !self.artist.is_loaded() {
            let env = self.init_ort()?;
            self.artist.load(&self.root_dir, &env)?;
        }
        self.artist.detect_top_k(&img, top_k, min_prob)
    }

    /// Drop whatever cached session reads `model_id`'s files.
    pub fn forget_deleted_model(&mut self, model_id: &str) {
        if model_id == crate::kaloscope::MODEL_ID {
            self.artist.unload();
        } else if model_id == self.model_id {
            self.unload_session();
        }
    }

    /// Load the shared ONNX Runtime library. Safe to call more than once.
    fn init_ort(&self) -> Result<ort::environment::Environment, AppError> {
        shared_ort_environment(&self.ort_library_path()).map_err(AppError::InterrogatorError)
    }

    /// Load the ONNX session and tag list for ONNX families, caching for subsequent calls.
    pub fn load_session(&mut self) -> Result<(), AppError> {
        if self.active_family.is_python() {
            return Err(AppError::InterrogatorError(format!(
                "Model '{}' requires the Python runtime and cannot be loaded as ONNX.",
                self.model_id
            )));
        }
        if self.session.is_some() {
            return Ok(());
        }

        let t = Instant::now();
        let env = self.init_ort()?;

        self.tag_list = match self.active_family {
            TaggerFamily::WdV3Onnx | TaggerFamily::PixaiV09Onnx | TaggerFamily::AnimetimmOnnx => {
                parse_tags_csv(&self.tags_path())?
            }
            TaggerFamily::PixaiV10Onnx => parse_pixai_v1_tags_json(&self.tags_path())?,
            TaggerFamily::CamieV2Onnx => parse_camie_v2_metadata(&self.tags_path())?,
            TaggerFamily::OppaiOracleOnnx => parse_oppaioracle_csv(&self.tags_path())?,
            TaggerFamily::Wd14SafetensorsPy | TaggerFamily::AnimetimmPy => unreachable!(),
        };

        self.animetimm_preprocess = if self.active_family == TaggerFamily::AnimetimmOnnx {
            let pp_path = self.model_dir().join("preprocess.json");
            Some(AnimetimmPreprocess::from_file(&pp_path)?)
        } else {
            None
        };

        let thread_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);

        eprintln!(
            "[interrogator] Loading model '{}' ({:.0} MB, {} threads)...",
            self.model_id,
            std::fs::metadata(self.model_path())
                .map(|m| m.len() as f64 / 1_048_576.0)
                .unwrap_or(0.0),
            thread_count
        );

        let session = Session::builder(&env)
            .map_err(|e| {
                AppError::InterrogatorError(format!("Failed to create session builder: {}", e))
            })?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level1)
            .map_err(|e| {
                AppError::InterrogatorError(format!("Failed to set optimization level: {}", e))
            })?
            .with_intra_threads(thread_count)
            .map_err(|e| AppError::InterrogatorError(format!("Failed to set thread count: {}", e)))?
            .commit_from_file(self.model_path())
            .map_err(|e| {
                AppError::InterrogatorError(format!("Failed to load ONNX model: {}", e))
            })?;

        eprintln!("[interrogator] Model loaded in {:.1?}", t.elapsed());

        let fallback_size = find_model(&self.model_id)
            .map(|m| m.input_size)
            .unwrap_or(448);

        let detected_input_size: u32 = {
            let input_outlet = session.inputs().first().ok_or_else(|| {
                AppError::InterrogatorError(format!(
                    "Model '{}' has no inputs; not a valid tagger.",
                    self.model_id
                ))
            })?;
            match input_outlet.dtype() {
                ort::value::ValueType::Tensor { shape, .. } => {
                    if shape.len() != 4 {
                        return Err(AppError::InterrogatorError(format!(
                            "Model '{}' input has rank {} (expected 4); not a supported tagger.",
                            self.model_id,
                            shape.len()
                        )));
                    }
                    let (ch_dim, h_dim, w_dim) = match self.active_family {
                        TaggerFamily::WdV3Onnx => (shape[3], shape[1], shape[2]),
                        _ => (shape[1], shape[2], shape[3]),
                    };
                    if ch_dim != -1 && ch_dim != 3 {
                        return Err(AppError::InterrogatorError(format!(
                            "Model '{}' expects {} channel(s) at input (expected 3); not a supported tagger.",
                            self.model_id, ch_dim
                        )));
                    }
                    if h_dim > 0 && w_dim > 0 && h_dim == w_dim {
                        h_dim as u32
                    } else {
                        fallback_size
                    }
                }
                _ => {
                    return Err(AppError::InterrogatorError(format!(
                        "Model '{}' input is not a tensor; not a supported tagger.",
                        self.model_id
                    )))
                }
            }
        };

        // Validate class count when the graph declares a static output class dim.
        let tag_count = self.tag_list.len();
        let output_outlet = if self.active_family == TaggerFamily::CamieV2Onnx {
            session
                .outputs()
                .get(1)
                .or_else(|| session.outputs().first())
        } else {
            session.outputs().first()
        };
        if let Some(outlet) = output_outlet {
            if let ort::value::ValueType::Tensor { shape, .. } = outlet.dtype() {
                if let Some(&dim) = shape.last() {
                    if dim != -1 && dim as usize != tag_count {
                        return Err(AppError::InterrogatorError(format!(
                            "Model '{}': output has {} classes but tag metadata has {} tags. Files do not match.",
                            self.model_id, dim, tag_count
                        )));
                    }
                }
            }
        }

        self.input_size = match self.active_family {
            TaggerFamily::AnimetimmOnnx => self
                .animetimm_preprocess
                .as_ref()
                .map(|c| c.crop_size.0)
                .unwrap_or(detected_input_size),
            _ => detected_input_size,
        };
        self.session = Some(session);
        Ok(())
    }

    /// Decode `image_bytes`, then run `interrogate`.
    pub fn interrogate_bytes(
        &mut self,
        image_bytes: &[u8],
        general_threshold: f32,
        character_threshold: f32,
        artist_threshold: Option<f32>,
    ) -> Result<InterrogationResult, AppError> {
        let thresholds = CategoryThresholds {
            general: general_threshold,
            character: character_threshold,
            copyright: 0.5,
            artist: 0.5,
            meta: general_threshold,
            rating: 0.0,
        };
        self.interrogate_bytes_with_thresholds(
            image_bytes,
            thresholds,
            artist_threshold,
            crate::kaloscope::MAX_ARTISTS,
        )
    }

    /// Decode `image_bytes`, then run `interrogate_with_thresholds`.
    pub fn interrogate_bytes_with_thresholds(
        &mut self,
        image_bytes: &[u8],
        thresholds: CategoryThresholds,
        artist_threshold: Option<f32>,
        artist_top_k: usize,
    ) -> Result<InterrogationResult, AppError> {
        let t = Instant::now();
        let img = image::load_from_memory(image_bytes)
            .map_err(|e| AppError::InterrogatorError(format!("Failed to decode image: {}", e)))?;
        eprintln!("[interrogator] Image decoded in {:.1?}", t.elapsed());
        self.interrogate_with_thresholds(img, thresholds, artist_threshold, artist_top_k)
    }

    /// Run the tagger and, when `artist_threshold` is set, Kaloscope artist
    /// detection, merging its artists into `artist_tags`.
    pub fn interrogate(
        &mut self,
        img: image::DynamicImage,
        general_threshold: f32,
        character_threshold: f32,
        artist_threshold: Option<f32>,
    ) -> Result<InterrogationResult, AppError> {
        let thresholds = CategoryThresholds {
            general: general_threshold,
            character: character_threshold,
            copyright: 0.5,
            artist: 0.5,
            meta: general_threshold,
            rating: 0.0,
        };
        self.interrogate_with_thresholds(
            img,
            thresholds,
            artist_threshold,
            crate::kaloscope::MAX_ARTISTS,
        )
    }

    /// Run the ONNX tagger with full category thresholds and optional Kaloscope artist pass.
    pub fn interrogate_with_thresholds(
        &mut self,
        img: image::DynamicImage,
        thresholds: CategoryThresholds,
        artist_threshold: Option<f32>,
        artist_top_k: usize,
    ) -> Result<InterrogationResult, AppError> {
        let detection = match artist_threshold {
            Some(threshold) => {
                if !self.artist.is_loaded() {
                    let env = self.init_ort()?;
                    self.artist.load(&self.root_dir, &env)?;
                }
                Some((
                    threshold,
                    self.artist.detect_top_k(&img, artist_top_k, 0.0)?,
                ))
            }
            None => None,
        };
        let mut result = self.run_inference_from_image_with_thresholds(img, thresholds)?;
        if let Some((threshold, guesses)) = detection {
            let (artists, below) = split_at_threshold(guesses, threshold);
            merge_artist_tags(&mut result.artist_tags, artists);
            result.artist_detection = Some(ArtistDetection {
                threshold,
                below_threshold: below,
            });
        }
        Ok(result)
    }

    /// Run inference on an already-decoded DynamicImage using legacy two-threshold signature.
    pub fn run_inference_from_image(
        &mut self,
        img: image::DynamicImage,
        general_threshold: f32,
        character_threshold: f32,
    ) -> Result<InterrogationResult, AppError> {
        self.run_inference_from_image_with_thresholds(
            img,
            CategoryThresholds {
                general: general_threshold,
                character: character_threshold,
                copyright: 0.5,
                artist: 0.5,
                meta: general_threshold,
                rating: 0.0,
            },
        )
    }

    /// Run ONNX inference on `img` with per-category `thresholds`.
    pub fn run_inference_from_image_with_thresholds(
        &mut self,
        img: image::DynamicImage,
        thresholds: CategoryThresholds,
    ) -> Result<InterrogationResult, AppError> {
        let input_size = self.input_size;
        let family = self.active_family;
        let animetimm_cfg = self.animetimm_preprocess.clone();

        let t_prep = Instant::now();
        let probs: Vec<f32> = {
            let session = self
                .session
                .as_mut()
                .ok_or_else(|| AppError::InterrogatorError("Model not loaded".into()))?;
            let output_names: Vec<String> = session
                .outputs()
                .iter()
                .map(|o| o.name().to_string())
                .collect();

            let (raw_values, apply_sigmoid): (Vec<f32>, bool) = match family {
                TaggerFamily::WdV3Onnx => {
                    let data = preprocess_wd_v3(&img, input_size);
                    eprintln!(
                        "[interrogator] Image preprocessed in {:.1?}",
                        t_prep.elapsed()
                    );
                    let shape = vec![1_i64, input_size as i64, input_size as i64, 3];
                    let tensor = ort::value::Tensor::from_array((shape, data)).map_err(|e| {
                        AppError::InterrogatorError(format!("Failed to create input tensor: {}", e))
                    })?;
                    let outputs = session.run(ort::inputs![tensor]).map_err(|e| {
                        AppError::InterrogatorError(format!("Inference failed: {}", e))
                    })?;
                    let out_name = output_names.first().ok_or_else(|| {
                        AppError::InterrogatorError("No output tensor found".into())
                    })?;
                    let (_, slice) = outputs
                        .get(out_name)
                        .ok_or_else(|| {
                            AppError::InterrogatorError("No output tensor found".into())
                        })?
                        .try_extract_tensor::<f32>()
                        .map_err(|e| {
                            AppError::InterrogatorError(format!("Failed to extract output: {}", e))
                        })?;
                    (slice.to_vec(), false)
                }
                TaggerFamily::OppaiOracleOnnx => {
                    let (pixels, mask) = preprocess_oppaioracle(&img, input_size);
                    eprintln!(
                        "[interrogator] Image preprocessed in {:.1?}",
                        t_prep.elapsed()
                    );
                    let px_shape = vec![1_i64, 3, input_size as i64, input_size as i64];
                    let mask_shape = vec![1_i64, input_size as i64, input_size as i64];
                    let px_tensor =
                        ort::value::Tensor::from_array((px_shape, pixels)).map_err(|e| {
                            AppError::InterrogatorError(format!(
                                "Failed to create pixel_values tensor: {}",
                                e
                            ))
                        })?;
                    let mask_tensor =
                        ort::value::Tensor::from_array((mask_shape, mask)).map_err(|e| {
                            AppError::InterrogatorError(format!(
                                "Failed to create padding_mask tensor: {}",
                                e
                            ))
                        })?;
                    let outputs = session
                        .run(ort::inputs![
                            "pixel_values" => px_tensor,
                            "padding_mask" => mask_tensor,
                        ])
                        .map_err(|e| {
                            AppError::InterrogatorError(format!("Inference failed: {}", e))
                        })?;
                    let out_name = if output_names.iter().any(|n| n == "probabilities") {
                        "probabilities"
                    } else {
                        output_names.first().map(|s| s.as_str()).ok_or_else(|| {
                            AppError::InterrogatorError("No output tensor found".into())
                        })?
                    };
                    let (_, slice) = outputs
                        .get(out_name)
                        .ok_or_else(|| {
                            AppError::InterrogatorError("No output tensor found".into())
                        })?
                        .try_extract_tensor::<f32>()
                        .map_err(|e| {
                            AppError::InterrogatorError(format!("Failed to extract output: {}", e))
                        })?;
                    (slice.to_vec(), false)
                }
                TaggerFamily::PixaiV09Onnx
                | TaggerFamily::PixaiV10Onnx
                | TaggerFamily::AnimetimmOnnx
                | TaggerFamily::CamieV2Onnx => {
                    let (data, tensor_size) = match family {
                        TaggerFamily::PixaiV09Onnx => {
                            (preprocess_pixai_v09(&img, input_size), input_size)
                        }
                        TaggerFamily::PixaiV10Onnx => {
                            (preprocess_pixai_v10(&img, input_size), input_size)
                        }
                        TaggerFamily::AnimetimmOnnx => {
                            let cfg = animetimm_cfg.unwrap_or_default();
                            (preprocess_animetimm(&img, &cfg), cfg.crop_size.0)
                        }
                        TaggerFamily::CamieV2Onnx => {
                            (preprocess_camie_v2(&img, input_size), input_size)
                        }
                        _ => unreachable!(),
                    };
                    eprintln!(
                        "[interrogator] Image preprocessed in {:.1?}",
                        t_prep.elapsed()
                    );
                    let shape = vec![1_i64, 3, tensor_size as i64, tensor_size as i64];
                    let tensor = ort::value::Tensor::from_array((shape, data)).map_err(|e| {
                        AppError::InterrogatorError(format!("Failed to create input tensor: {}", e))
                    })?;
                    let outputs = session.run(ort::inputs![tensor]).map_err(|e| {
                        AppError::InterrogatorError(format!("Inference failed: {}", e))
                    })?;

                    let (out_name, needs_sigmoid) = match family {
                        TaggerFamily::PixaiV09Onnx | TaggerFamily::AnimetimmOnnx => {
                            if let Some(pred) =
                                output_names.iter().find(|n| n.as_str() == "prediction")
                            {
                                (pred.as_str(), false)
                            } else if let Some(logits) =
                                output_names.iter().find(|n| n.as_str() == "logits")
                            {
                                (logits.as_str(), true)
                            } else {
                                (
                                    output_names.first().map(|s| s.as_str()).ok_or_else(|| {
                                        AppError::InterrogatorError("No output tensor found".into())
                                    })?,
                                    true,
                                )
                            }
                        }
                        TaggerFamily::PixaiV10Onnx => (
                            output_names.first().map(|s| s.as_str()).ok_or_else(|| {
                                AppError::InterrogatorError("No output tensor found".into())
                            })?,
                            true,
                        ),
                        TaggerFamily::CamieV2Onnx => (
                            output_names
                                .get(1)
                                .or_else(|| output_names.first())
                                .map(|s| s.as_str())
                                .ok_or_else(|| {
                                    AppError::InterrogatorError("No output tensor found".into())
                                })?,
                            true,
                        ),
                        _ => unreachable!(),
                    };
                    let (_, slice) = outputs
                        .get(out_name)
                        .ok_or_else(|| {
                            AppError::InterrogatorError("No output tensor found".into())
                        })?
                        .try_extract_tensor::<f32>()
                        .map_err(|e| {
                            AppError::InterrogatorError(format!("Failed to extract output: {}", e))
                        })?;
                    (slice.to_vec(), needs_sigmoid)
                }
                TaggerFamily::Wd14SafetensorsPy | TaggerFamily::AnimetimmPy => {
                    return Err(AppError::InterrogatorError(format!(
                        "Model '{}' runs on the Python runtime, not ONNX.",
                        self.model_id
                    )));
                }
            };

            if apply_sigmoid {
                raw_values.into_iter().map(sigmoid).collect()
            } else {
                raw_values
            }
        };

        eprintln!(
            "[interrogator] Inference completed: {} probabilities, tag_list: {} tags",
            probs.len(),
            self.tag_list.len()
        );

        if probs.len() != self.tag_list.len() {
            return Err(AppError::InterrogatorError(format!(
                "Model '{}' output has {} probabilities but tag metadata has {} tags; the files do not match.",
                self.model_id,
                probs.len(),
                self.tag_list.len(),
            )));
        }

        Ok(partition_probabilities(&probs, &self.tag_list, thresholds))
    }
}

/// Split Kaloscope's guesses into the ones at or above `threshold` and the rest,
/// keeping their order.
pub(crate) fn split_at_threshold(
    guesses: Vec<TagResult>,
    threshold: f32,
) -> (Vec<TagResult>, Vec<TagResult>) {
    guesses.into_iter().partition(|t| t.confidence >= threshold)
}

/// Add detected artists to the tagger's own artist tags (custom taggers may
/// have an artist category), keeping the higher confidence for duplicates.
pub(crate) fn merge_artist_tags(tags: &mut Vec<TagResult>, detected: Vec<TagResult>) {
    for artist in detected {
        match tags.iter_mut().find(|t| t.name == artist.name) {
            Some(existing) => existing.confidence = existing.confidence.max(artist.confidence),
            None => tags.push(artist),
        }
    }
    tags.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
}

// ---------------------------------------------------------------------------
// Path-based download/status helpers.
//
// These operate on a plain `model_dir` path so callers can clone the directory
// out from under the interrogator's RwLock and run the (multi-second, network)
// downloads WITHOUT holding the guard across the await — per the project rule
// that guards must be dropped before awaiting I/O.
// ---------------------------------------------------------------------------

fn model_path_in(model_dir: &std::path::Path) -> PathBuf {
    model_dir.join(MODEL_FILENAME)
}

fn tags_path_in(model_dir: &std::path::Path) -> PathBuf {
    model_dir.join(TAGS_FILENAME)
}

pub(crate) fn default_ort_root_dir() -> PathBuf {
    config::app_data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("interrogator")
}

pub(crate) fn ort_library_path_in(model_dir: &std::path::Path) -> PathBuf {
    model_dir.join(ORT_LIB_NAME)
}

/// Return the process-wide ONNX Runtime environment using the default
/// `{app_data_dir}/interrogator` shared library location.
pub(crate) fn shared_ort_env_default() -> Result<ort::environment::Environment, AppError> {
    let lib_path = ort_library_path_in(&default_ort_root_dir());
    shared_ort_environment(&lib_path).map_err(AppError::InterrogatorError)
}

/// Return the process-wide ONNX Runtime environment, loading the shared
/// library at `lib_path` on first call. `ort` enforces a single
/// `Environment` per process (`CURRENT_ENV` rejects any second `build()`),
/// so tagger, Kaloscope, and TrustMark share this handle.
pub(crate) fn shared_ort_environment(
    lib_path: &Path,
) -> Result<ort::environment::Environment, String> {
    static ORT_ENV: Mutex<Option<ort::environment::Environment>> = Mutex::new(None);
    let mut guard = ORT_ENV
        .lock()
        .map_err(|_| "ONNX Runtime environment lock poisoned".to_string())?;
    if let Some(env) = guard.as_ref() {
        return Ok(env.clone());
    }
    let env = ort::init_from(lib_path)
        .map_err(|e| {
            format!(
                "Failed to load ONNX Runtime library at '{}': {}",
                lib_path.display(),
                e
            )
        })?
        .build()
        .map_err(|e| format!("Failed to initialize ONNX Runtime environment: {}", e))?;
    *guard = Some(env.clone());
    Ok(env)
}

pub fn is_model_downloaded_at(model_dir: &std::path::Path) -> bool {
    model_path_in(model_dir).exists() && tags_path_in(model_dir).exists()
}

pub fn is_builtin_model_downloaded_at(
    model_dir: &std::path::Path,
    info: &InterrogatorModelInfo,
) -> bool {
    info.files.iter().all(|file| model_dir.join(file).exists())
}

pub fn is_model_id_downloaded_at(model_id: &str, model_dir: &std::path::Path) -> bool {
    if model_id == crate::kaloscope::MODEL_ID {
        return crate::kaloscope::is_downloaded_at(model_dir.parent().unwrap_or(model_dir));
    }
    if let Ok(info) = find_model(model_id) {
        is_builtin_model_downloaded_at(model_dir, info)
    } else {
        is_model_downloaded_at(model_dir)
    }
}

pub fn is_ort_library_present_at(root_dir: &std::path::Path) -> bool {
    ort_library_path_in(root_dir).exists()
}

/// Move a pre-picker install (`interrogator/model.onnx`) into the default
/// model's subdirectory so existing users are not made to re-download 1.2 GB.
///
/// Best-effort and idempotent: any failure leaves the legacy files where they
/// are and the model simply downloads into the new layout.
pub fn migrate_legacy_layout(root_dir: &std::path::Path) {
    let legacy_model = root_dir.join(MODEL_FILENAME);
    if !legacy_model.exists() {
        return;
    }
    let dest_dir = root_dir.join(DEFAULT_INTERROGATOR_MODEL);
    if dest_dir.join(MODEL_FILENAME).exists() {
        return;
    }
    if let Err(e) = std::fs::create_dir_all(&dest_dir) {
        eprintln!("[interrogator] Legacy migration skipped (mkdir failed): {e}");
        return;
    }
    if let Err(e) = std::fs::rename(&legacy_model, dest_dir.join(MODEL_FILENAME)) {
        eprintln!("[interrogator] Legacy migration skipped (rename failed): {e}");
        return;
    }
    let legacy_tags = root_dir.join(TAGS_FILENAME);
    if legacy_tags.exists() {
        std::fs::rename(&legacy_tags, dest_dir.join(TAGS_FILENAME)).ok();
    }
    eprintln!(
        "[interrogator] Migrated legacy tagger files into {}",
        dest_dir.display()
    );
}

/// Delete a downloaded built-in model's files, freeing the 0.4-1.2 GB it occupies.
/// The shared ONNX Runtime library lives at the root and is left alone.
/// This function NEVER deletes files for custom models -- use
/// `remove_custom_interrogator_model` to deregister a custom model without
/// touching disk.
pub fn delete_model_files_at(
    root_dir: &std::path::Path,
    model_id: &str,
    custom_models: &[config::CustomInterrogatorModel],
) -> Result<(), AppError> {
    if model_id == crate::kaloscope::MODEL_ID {
        return crate::kaloscope::delete_files_at(root_dir);
    }
    if custom_models.iter().any(|m| m.id == model_id) {
        return Err(AppError::InterrogatorError(format!(
            "Cannot delete files for custom model '{}'. Use remove_custom_interrogator_model to deregister it without touching disk.",
            model_id
        )));
    }
    let info = find_model(model_id)?;
    let dir = root_dir.join(info.id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// Download model files from HuggingFace if not already present.
#[cfg(feature = "desktop")]
pub async fn ensure_model_downloaded_at(
    app: &AppHandle,
    client: &reqwest::Client,
    model_dir: &std::path::Path,
    model_id: &str,
) -> Result<(), AppError> {
    let info = find_model(model_id)?;
    std::fs::create_dir_all(model_dir)?;
    for &filename in info.files {
        let dest = model_dir.join(filename);
        if !dest.exists() {
            let url = file_url(info, filename);
            let label = if info.files.len() > 2 || filename != MODEL_FILENAME {
                format!("{} ({})", info.label, filename)
            } else {
                info.label.to_string()
            };
            download_with_progress(app, client, &url, &dest, &label).await?;
        }
    }
    Ok(())
}

/// Download the ONNX Runtime shared library, invoking `on_progress(downloaded, total, done)`.
pub(crate) async fn ensure_ort_library_with_progress<F>(
    client: &reqwest::Client,
    root_dir: &std::path::Path,
    on_progress: F,
) -> Result<(), AppError>
where
    F: FnMut(u64, u64, bool),
{
    if is_ort_library_present_at(root_dir) {
        return Ok(());
    }
    let sources = ort_download_sources()?;
    ensure_ort_library_from_sources_with_progress(client, root_dir, &sources, on_progress).await
}

async fn ensure_ort_library_from_sources_with_progress<F>(
    client: &reqwest::Client,
    root_dir: &std::path::Path,
    sources: &[OrtSource],
    mut on_progress: F,
) -> Result<(), AppError>
where
    F: FnMut(u64, u64, bool),
{
    if is_ort_library_present_at(root_dir) {
        return Ok(());
    }
    std::fs::create_dir_all(root_dir)?;
    let dest = ort_library_path_in(root_dir);
    let mut errors: Vec<String> = Vec::new();

    for source in sources {
        let archive_path = root_dir.join(source.archive_name);
        let part = crate::comfyui::client::partial_download_path(&archive_path);
        let attempt: Result<(), AppError> = async {
            let (downloaded, expected_len) =
                stream_download_with_progress(client, &source.url, &archive_path, |d, t, done| {
                    on_progress(d, t, done);
                })
                .await?;
            commit_partial_download(&part, &archive_path, downloaded, expected_len)?;
            extract_ort_library_by_kind(&archive_path, &source.kind, &dest)?;
            Ok(())
        }
        .await;

        crate::download::cleanup_partial_download(&part);
        let _ = std::fs::remove_file(&archive_path);

        match attempt {
            Ok(()) => return Ok(()),
            Err(e) => {
                log::warn!(
                    "[interrogator] ONNX Runtime mirror '{}' ({}) failed: {}",
                    source.mirror_name,
                    crate::comfyui::client::redact_url_for_display(&source.url),
                    e
                );
                errors.push(format!("{}: {}", source.mirror_name, e));
            }
        }
    }

    Err(AppError::InterrogatorError(format!(
        "Failed to download ONNX Runtime v{}: {}",
        ORT_VERSION,
        errors.join("; ")
    )))
}

/// Download the ONNX Runtime shared library if not already present.
#[cfg(feature = "desktop")]
pub async fn ensure_ort_library_at(
    app: &AppHandle,
    client: &reqwest::Client,
    root_dir: &std::path::Path,
) -> Result<(), AppError> {
    let app2 = app.clone();
    ensure_ort_library_with_progress(client, root_dir, move |downloaded, total, done| {
        app2.emit(
            "interrogator:download_progress",
            DownloadProgress {
                filename: "ONNX Runtime".to_string(),
                downloaded,
                total,
                done,
            },
        )
        .ok();
    })
    .await
}

/// Download model files without AppHandle (for browser mode).
pub async fn ensure_model_downloaded_headless_at(
    client: &reqwest::Client,
    model_dir: &std::path::Path,
    model_id: &str,
) -> Result<(), AppError> {
    let info = find_model(model_id)?;
    std::fs::create_dir_all(model_dir)?;
    for &filename in info.files {
        let dest = model_dir.join(filename);
        if !dest.exists() {
            let url = file_url(info, filename);
            download_simple(client, &url, &dest).await?;
        }
    }
    Ok(())
}

/// Download ONNX Runtime without AppHandle (for browser mode).
pub async fn ensure_ort_library_headless_at(
    client: &reqwest::Client,
    root_dir: &std::path::Path,
) -> Result<(), AppError> {
    ensure_ort_library_with_progress(client, root_dir, |_, _, _| {}).await
}

/// Parse the selected_tags.csv file to extract tag names and categories.
/// Fails with a clear error if required columns (tag_id, name, category, count)
/// are missing or if the category value cannot be parsed as an integer.
fn parse_tags_csv(path: &std::path::Path) -> Result<Vec<TagDef>, AppError> {
    let mut reader = csv::Reader::from_path(path)
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read tags CSV: {}", e)))?;

    let (name_idx, category_idx) = {
        let headers = reader.headers().map_err(|e| {
            AppError::InterrogatorError(format!("Failed to read CSV headers: {}", e))
        })?;
        for col in &["tag_id", "name", "category", "count"] {
            if !headers.iter().any(|h| h == *col) {
                return Err(AppError::InterrogatorError(format!(
                    "selected_tags.csv is missing required column '{}'. Use a WD v3-family tagger's selected_tags.csv (path: {}).",
                    col,
                    path.display()
                )));
            }
        }
        let name_idx = headers.iter().position(|h| h == "name").unwrap();
        let category_idx = headers.iter().position(|h| h == "category").unwrap();
        (name_idx, category_idx)
    };

    let mut tags = Vec::new();
    for result in reader.records() {
        let record =
            result.map_err(|e| AppError::InterrogatorError(format!("CSV parse error: {}", e)))?;
        let name = record.get(name_idx).unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let category_str = record.get(category_idx).unwrap_or("");
        if category_str.is_empty() {
            return Err(AppError::InterrogatorError(format!(
                "selected_tags.csv: 'category' field is empty for tag '{}'. Expected an integer (0=general, 1=artist, 3=copyright, 4=character, 9=rating).",
                name
            )));
        }
        let category: u8 = category_str.parse().map_err(|_| {
            AppError::InterrogatorError(format!(
                "selected_tags.csv: category '{}' for tag '{}' is not a valid integer. Use a WD v3-family tagger's selected_tags.csv.",
                category_str, name
            ))
        })?;
        tags.push(TagDef { name, category });
    }
    Ok(tags)
}

/// Stream `url` into `<dest>.part`, calling `on_progress(downloaded, total, done)`.
/// Callers must finalize `<dest>.part` into `dest` (see `commit_partial_download`).
pub(crate) async fn stream_download_with_progress<F>(
    client: &reqwest::Client,
    url: &str,
    dest: &std::path::Path,
    mut on_progress: F,
) -> Result<(u64, Option<u64>), AppError>
where
    F: FnMut(u64, u64, bool),
{
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // Stream into `<dest>.part` (see `commit_partial_download`).
    let part = crate::comfyui::client::partial_download_path(dest);
    let label = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let shown_url = crate::comfyui::client::redact_url_for_display(url);
    let res = crate::download::download_resumable(
        &part,
        &shown_url,
        &label,
        crate::download::STALL_TIMEOUT,
        crate::download::RESPONSE_TIMEOUT,
        crate::download::MAX_TRANSIENT_RETRIES,
        |resume| {
            let client = client.clone();
            let url = url.to_string();
            async move {
                let mut req = client.get(&url);
                if let Some(r) = resume {
                    req = r.apply_to_builder(req);
                }
                req.send()
                    .await
                    .map_err(|e| AppError::HttpError(e.without_url()))
            }
        },
        |resp| {
            if !resp.status().is_success() {
                return Err(AppError::InterrogatorError(format!(
                    "Download from {} returned status {}",
                    shown_url,
                    resp.status()
                )));
            }
            Ok(())
        },
        |downloaded, total| on_progress(downloaded, total, false),
        || false,
    )
    .await
    .map_err(|e| match e {
        AppError::InterrogatorError(_) => e,
        other => {
            AppError::InterrogatorError(format!("Download from {} failed: {}", shown_url, other))
        }
    })?;

    on_progress(res.downloaded, res.expected_len.unwrap_or(0), true);
    Ok((res.downloaded, res.expected_len))
}

/// Download a file with progress events emitted to the frontend.
#[cfg(feature = "desktop")]
pub(crate) async fn download_with_progress(
    app: &AppHandle,
    client: &reqwest::Client,
    url: &str,
    dest: &std::path::Path,
    label: &str,
) -> Result<(), AppError> {
    let part = crate::comfyui::client::partial_download_path(dest);
    let app2 = app.clone();
    let label_owned = label.to_string();
    let (downloaded, expected_len) =
        stream_download_with_progress(client, url, dest, move |downloaded, total, done| {
            app2.emit(
                "interrogator:download_progress",
                DownloadProgress {
                    filename: label_owned.clone(),
                    downloaded,
                    total,
                    done,
                },
            )
            .ok();
        })
        .await?;

    commit_partial_download(&part, dest, downloaded, expected_len)
}

/// Move a finished `<dest>.part` download into place once its size matches
/// the server's Content-Length (when one was sent); removes the `.part` file
/// on failure. `is_model_downloaded_at` only checks that files exist, so an
/// interrupted download must never be written under the final name.
pub(crate) fn commit_partial_download(
    part: &std::path::Path,
    dest: &std::path::Path,
    downloaded: u64,
    expected_len: Option<u64>,
) -> Result<(), AppError> {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let result = crate::comfyui::client::check_download_length(&name, downloaded, expected_len)
        .and_then(|()| std::fs::rename(part, dest).map_err(AppError::from));
    if result.is_err() {
        crate::download::cleanup_partial_download(part);
    } else {
        let _ = std::fs::remove_file(crate::download::part_meta_path(part));
    }
    result
}

/// Simple download without progress events (for browser mode headless usage).
pub(crate) async fn download_simple(
    client: &reqwest::Client,
    url: &str,
    dest: &std::path::Path,
) -> Result<(), AppError> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let shown_url = crate::comfyui::client::redact_url_for_display(url);
    let resp = client.get(url).send().await.map_err(|e| {
        AppError::InterrogatorError(format!(
            "Download from {} failed: {}",
            shown_url,
            e.without_url()
        ))
    })?;
    if !resp.status().is_success() {
        return Err(AppError::InterrogatorError(format!(
            "Download from {} returned status {}",
            shown_url,
            resp.status()
        )));
    }
    let expected_len = resp.content_length();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| AppError::InterrogatorError(format!("Download read error: {}", e)))?;
    let part = crate::comfyui::client::partial_download_path(dest);
    if let Err(e) = std::fs::write(&part, &bytes) {
        let _ = std::fs::remove_file(&part);
        return Err(e.into());
    }
    commit_partial_download(&part, dest, bytes.len() as u64, expected_len)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum OrtArchiveKind {
    #[cfg(target_os = "windows")]
    GitHubZip,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    GitHubTgz,
    NuGetNupkg {
        entry_path: &'static str,
    },
}

#[derive(Debug, Clone)]
struct OrtSource {
    mirror_name: &'static str,
    url: String,
    archive_name: &'static str,
    kind: OrtArchiveKind,
}

fn ort_nuget_url() -> String {
    format!(
        "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/{v}/microsoft.ml.onnxruntime.{v}.nupkg",
        v = ORT_VERSION
    )
}

/// Ordered mirror list (GitHub Releases primary, Microsoft NuGet fallback)
/// for the active OS and CPU architecture.
fn ort_download_sources() -> Result<Vec<OrtSource>, AppError> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Ok(vec![
            OrtSource {
                mirror_name: "GitHub Releases",
                url: format!(
                    "https://github.com/microsoft/onnxruntime/releases/download/v{0}/onnxruntime-win-x64-{0}.zip",
                    ORT_VERSION
                ),
                archive_name: "ort_runtime.zip",
                kind: OrtArchiveKind::GitHubZip,
            },
            OrtSource {
                mirror_name: "NuGet",
                url: ort_nuget_url(),
                archive_name: "ort_runtime.nupkg.zip",
                kind: OrtArchiveKind::NuGetNupkg {
                    entry_path: "runtimes/win-x64/native/onnxruntime.dll",
                },
            },
        ])
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        Ok(vec![
            OrtSource {
                mirror_name: "GitHub Releases",
                url: format!(
                    "https://github.com/microsoft/onnxruntime/releases/download/v{0}/onnxruntime-win-arm64-{0}.zip",
                    ORT_VERSION
                ),
                archive_name: "ort_runtime.zip",
                kind: OrtArchiveKind::GitHubZip,
            },
            OrtSource {
                mirror_name: "NuGet",
                url: ort_nuget_url(),
                archive_name: "ort_runtime.nupkg.zip",
                kind: OrtArchiveKind::NuGetNupkg {
                    entry_path: "runtimes/win-arm64/native/onnxruntime.dll",
                },
            },
        ])
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Ok(vec![
            OrtSource {
                mirror_name: "GitHub Releases",
                url: format!(
                    "https://github.com/microsoft/onnxruntime/releases/download/v{0}/onnxruntime-linux-x64-{0}.tgz",
                    ORT_VERSION
                ),
                archive_name: "ort_runtime.tgz",
                kind: OrtArchiveKind::GitHubTgz,
            },
            OrtSource {
                mirror_name: "NuGet",
                url: ort_nuget_url(),
                archive_name: "ort_runtime.nupkg.zip",
                kind: OrtArchiveKind::NuGetNupkg {
                    entry_path: "runtimes/linux-x64/native/libonnxruntime.so",
                },
            },
        ])
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        Ok(vec![
            OrtSource {
                mirror_name: "GitHub Releases",
                url: format!(
                    "https://github.com/microsoft/onnxruntime/releases/download/v{0}/onnxruntime-linux-aarch64-{0}.tgz",
                    ORT_VERSION
                ),
                archive_name: "ort_runtime.tgz",
                kind: OrtArchiveKind::GitHubTgz,
            },
            OrtSource {
                mirror_name: "NuGet",
                url: ort_nuget_url(),
                archive_name: "ort_runtime.nupkg.zip",
                kind: OrtArchiveKind::NuGetNupkg {
                    entry_path: "runtimes/linux-arm64/native/libonnxruntime.so",
                },
            },
        ])
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Ok(vec![
            OrtSource {
                mirror_name: "GitHub Releases",
                url: format!(
                    "https://github.com/microsoft/onnxruntime/releases/download/v{0}/onnxruntime-osx-arm64-{0}.tgz",
                    ORT_VERSION
                ),
                archive_name: "ort_runtime.tgz",
                kind: OrtArchiveKind::GitHubTgz,
            },
            OrtSource {
                mirror_name: "NuGet",
                url: ort_nuget_url(),
                archive_name: "ort_runtime.nupkg.zip",
                kind: OrtArchiveKind::NuGetNupkg {
                    entry_path: "runtimes/osx-arm64/native/libonnxruntime.dylib",
                },
            },
        ])
    }
    #[cfg(not(any(
        all(
            target_os = "windows",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "macos", target_arch = "aarch64"),
    )))]
    {
        Err(AppError::InterrogatorError(format!(
            "ONNX Runtime {} does not publish pre-built binaries for {}/{} (Intel macOS x86_64 is unsupported; Apple Silicon is required for ONNX models).",
            ORT_VERSION,
            std::env::consts::OS,
            std::env::consts::ARCH
        )))
    }
}

/// Extract a single exact RID-scoped shared library entry from a `.nupkg` ZIP archive.
fn extract_ort_library_from_nupkg(
    archive_path: &std::path::Path,
    entry_path: &str,
    dest: &std::path::Path,
) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read nupkg zip: {}", e)))?;

    let tmp_dest = crate::comfyui::client::partial_download_path(dest);
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| AppError::InterrogatorError(format!("Failed to read zip entry: {}", e)))?;
        if entry
            .name()
            .is_ok_and(|name| name.eq_ignore_ascii_case(entry_path))
        {
            let write_result: Result<(), AppError> = (|| {
                use std::io::Write;
                let mut outfile = std::fs::File::create(&tmp_dest)?;
                std::io::copy(&mut entry, &mut outfile)?;
                outfile.flush()?;
                drop(outfile);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(&tmp_dest, std::fs::Permissions::from_mode(0o755));
                }
                std::fs::rename(&tmp_dest, dest)?;
                Ok(())
            })();
            if write_result.is_err() {
                let _ = std::fs::remove_file(&tmp_dest);
            }
            return write_result;
        }
    }
    Err(AppError::InterrogatorError(format!(
        "ONNX Runtime library '{}' not found in NuGet package",
        entry_path
    )))
}

#[cfg(target_os = "linux")]
fn extract_ort_library_tgz(
    archive_path: &std::path::Path,
    dest: &std::path::Path,
) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    for entry in archive
        .entries()
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read tar: {}", e)))?
    {
        let mut entry = entry
            .map_err(|e| AppError::InterrogatorError(format!("Failed to read tar entry: {}", e)))?;
        let path = entry
            .path()
            .map_err(|e| AppError::InterrogatorError(format!("Invalid path: {}", e)))?;

        // Look for the versioned .so file (e.g., libonnxruntime.so.1.24.2)
        if let Some(name) = path.file_name() {
            let name = name.to_string_lossy();
            if name.starts_with("libonnxruntime.so.1.") {
                entry.unpack(dest).map_err(|e| {
                    AppError::InterrogatorError(format!("Failed to extract library: {}", e))
                })?;
                return Ok(());
            }
        }
    }
    Err(AppError::InterrogatorError(
        "ONNX Runtime library not found in archive".into(),
    ))
}

#[cfg(target_os = "macos")]
fn extract_ort_library_tgz(
    archive_path: &std::path::Path,
    dest: &std::path::Path,
) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    for entry in archive
        .entries()
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read tar: {}", e)))?
    {
        let mut entry = entry
            .map_err(|e| AppError::InterrogatorError(format!("Failed to read tar entry: {}", e)))?;
        let path = entry
            .path()
            .map_err(|e| AppError::InterrogatorError(format!("Invalid path: {}", e)))?;

        // Look for the versioned .dylib file (e.g. libonnxruntime.1.24.2.dylib)
        if let Some(name) = path.file_name() {
            let name = name.to_string_lossy();
            if name.starts_with("libonnxruntime.")
                && name.ends_with(".dylib")
                && name != "libonnxruntime.dylib"
            {
                entry.unpack(dest).map_err(|e| {
                    AppError::InterrogatorError(format!("Failed to extract library: {}", e))
                })?;
                return Ok(());
            }
        }
    }
    Err(AppError::InterrogatorError(
        "ONNX Runtime library not found in archive".into(),
    ))
}

#[cfg(target_os = "windows")]
fn extract_ort_library_zip(
    archive_path: &std::path::Path,
    dest: &std::path::Path,
) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::InterrogatorError(format!("Failed to read zip: {}", e)))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| AppError::InterrogatorError(format!("Failed to read zip entry: {}", e)))?;
        if entry
            .name()
            .is_ok_and(|name| name.ends_with("onnxruntime.dll"))
        {
            let mut outfile = std::fs::File::create(dest)?;
            std::io::copy(&mut entry, &mut outfile)?;
            return Ok(());
        }
    }
    Err(AppError::InterrogatorError(
        "ONNX Runtime DLL not found in archive".into(),
    ))
}

/// Extract the ONNX Runtime shared library from a downloaded archive.
fn extract_ort_library_by_kind(
    archive_path: &std::path::Path,
    kind: &OrtArchiveKind,
    dest: &std::path::Path,
) -> Result<(), AppError> {
    match kind {
        #[cfg(target_os = "windows")]
        OrtArchiveKind::GitHubZip => extract_ort_library_zip(archive_path, dest),
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        OrtArchiveKind::GitHubTgz => extract_ort_library_tgz(archive_path, dest),
        OrtArchiveKind::NuGetNupkg { entry_path } => {
            extract_ort_library_from_nupkg(archive_path, entry_path, dest)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mooshieui-interrogator-test-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn split_at_threshold_keeps_near_misses_in_order() {
        let tag = |name: &str, confidence: f32| TagResult {
            name: name.to_string(),
            confidence,
        };
        let (hits, below) =
            split_at_threshold(vec![tag("a", 0.3), tag("b", 0.1), tag("c", 0.04)], 0.1);
        assert_eq!(
            hits.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(
            below.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["c"]
        );
        let (hits, below) = split_at_threshold(vec![tag("a", 0.05), tag("b", 0.02)], 0.1);
        assert!(hits.is_empty());
        assert_eq!(below.len(), 2);
    }

    #[test]
    fn merge_artist_tags_dedupes_and_sorts() {
        let tag = |name: &str, confidence: f32| TagResult {
            name: name.to_string(),
            confidence,
        };
        let mut tags = vec![tag("a", 0.6), tag("b", 0.2)];
        merge_artist_tags(&mut tags, vec![tag("b", 0.9), tag("c", 0.3)]);
        let got: Vec<(&str, f32)> = tags
            .iter()
            .map(|t| (t.name.as_str(), t.confidence))
            .collect();
        assert_eq!(got, vec![("b", 0.9), ("a", 0.6), ("c", 0.3)]);
    }

    #[test]
    fn statuses_list_the_artist_detector_last_and_deletes_it() {
        let root = scratch_dir("artist-status");
        let statuses = model_statuses_with_custom(&root, &[]);
        let last = statuses.last().unwrap();
        assert!(last.is_artist_detector && !last.downloaded);
        assert_eq!(last.id, crate::kaloscope::MODEL_ID);
        assert_eq!(statuses.iter().filter(|s| s.is_artist_detector).count(), 1);

        let dir = crate::kaloscope::model_dir(&root);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(crate::kaloscope::MODEL_FILENAME), b"x").unwrap();
        std::fs::write(dir.join(crate::kaloscope::LABELS_FILENAME), b"[]").unwrap();
        assert!(
            model_statuses_with_custom(&root, &[])
                .last()
                .unwrap()
                .downloaded
        );
        delete_model_files_at(&root, crate::kaloscope::MODEL_ID, &[]).unwrap();
        assert!(!dir.exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn default_model_is_first_registry_entry() {
        assert_eq!(INTERROGATOR_MODELS[0].id, DEFAULT_INTERROGATOR_MODEL);
    }

    #[test]
    fn registry_ids_are_unique_and_well_formed() {
        let mut ids: Vec<&str> = INTERROGATOR_MODELS.iter().map(|m| m.id).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "duplicate interrogator model id");

        for m in INTERROGATOR_MODELS {
            assert!(!m.label.is_empty(), "{} has no label", m.id);
            assert!(!m.group.is_empty(), "{} has no group", m.id);
            assert!(!m.description.is_empty(), "{} has no description", m.id);
            assert!(!m.files.is_empty(), "{} has no files", m.id);
            assert!(m.repo.contains('/'), "{} repo is not owner/name", m.id);
            assert!(m.size_bytes > 0, "{} has no size", m.id);
            assert!(m.input_size > 0, "{} has no input size", m.id);
            assert_eq!(
                m.requires_python,
                m.family.is_python(),
                "{} python mismatch",
                m.id
            );
        }
    }

    #[test]
    fn builtin_multifile_download_requires_all_files() {
        let root = scratch_dir("multifile");
        let info = find_model("pixai-v1.0").unwrap();
        let dir = root.join(info.id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("model.onnx"), b"a").unwrap();
        assert!(!is_builtin_model_downloaded_at(&dir, info));
        std::fs::write(dir.join("model.onnx.data"), b"b").unwrap();
        assert!(!is_builtin_model_downloaded_at(&dir, info));
        std::fs::write(dir.join("tags.json"), b"{}").unwrap();
        assert!(is_builtin_model_downloaded_at(&dir, info));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn find_model_resolves_known_ids() {
        for m in INTERROGATOR_MODELS {
            assert_eq!(find_model(m.id).unwrap().id, m.id);
        }
    }

    #[test]
    fn find_model_errors_for_unknown_id() {
        assert!(find_model("").is_err());
        assert!(find_model("not-a-real-tagger").is_err());
    }

    #[test]
    fn file_url_points_at_the_repo_resolve_path() {
        let info = find_model("wd-vit-tagger-v3").unwrap();
        assert_eq!(
            file_url(info, MODEL_FILENAME),
            "https://huggingface.co/SmilingWolf/wd-vit-tagger-v3/resolve/main/model.onnx"
        );
    }

    #[test]
    fn migration_moves_legacy_files_into_the_default_model_dir() {
        let root = scratch_dir("migrate");
        std::fs::write(root.join(MODEL_FILENAME), b"onnx").unwrap();
        std::fs::write(root.join(TAGS_FILENAME), b"tags").unwrap();

        migrate_legacy_layout(&root);

        let dest = root.join(DEFAULT_INTERROGATOR_MODEL);
        assert!(is_model_downloaded_at(&dest));
        assert!(!root.join(MODEL_FILENAME).exists());
        assert!(!root.join(TAGS_FILENAME).exists());
        assert_eq!(std::fs::read(dest.join(MODEL_FILENAME)).unwrap(), b"onnx");

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn migration_is_a_noop_without_legacy_files() {
        let root = scratch_dir("migrate-noop");
        migrate_legacy_layout(&root);
        assert!(!root.join(DEFAULT_INTERROGATOR_MODEL).exists());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn migration_does_not_clobber_an_already_migrated_model() {
        let root = scratch_dir("migrate-existing");
        let dest = root.join(DEFAULT_INTERROGATOR_MODEL);
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join(MODEL_FILENAME), b"new").unwrap();
        std::fs::write(root.join(MODEL_FILENAME), b"legacy").unwrap();

        migrate_legacy_layout(&root);

        assert_eq!(std::fs::read(dest.join(MODEL_FILENAME)).unwrap(), b"new");
        assert!(root.join(MODEL_FILENAME).exists());

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn ort_library_lives_at_the_root_not_inside_a_model_dir() {
        let root = scratch_dir("ort-root");
        std::fs::write(ort_library_path_in(&root), b"lib").unwrap();
        assert!(is_ort_library_present_at(&root));
        assert!(!is_ort_library_present_at(
            &root.join(DEFAULT_INTERROGATOR_MODEL)
        ));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn delete_removes_only_the_named_model() {
        let root = scratch_dir("delete");
        for id in ["wd-vit-tagger-v3", "wd-swinv2-tagger-v3"] {
            let dir = root.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(MODEL_FILENAME), b"onnx").unwrap();
            std::fs::write(dir.join(TAGS_FILENAME), b"tags").unwrap();
        }
        std::fs::write(ort_library_path_in(&root), b"lib").unwrap();

        delete_model_files_at(&root, "wd-vit-tagger-v3", &[]).unwrap();

        assert!(!root.join("wd-vit-tagger-v3").exists());
        assert!(is_model_downloaded_at(&root.join("wd-swinv2-tagger-v3")));
        assert!(is_ort_library_present_at(&root));

        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn deleting_a_model_that_was_never_downloaded_succeeds() {
        let root = scratch_dir("delete-missing");
        assert!(delete_model_files_at(&root, "wd-convnext-tagger-v3", &[]).is_ok());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn deleting_a_custom_model_is_refused() {
        let root = scratch_dir("delete-custom");
        let custom = vec![config::CustomInterrogatorModel {
            id: "custom-my-tagger".to_string(),
            label: "My Tagger".to_string(),
            path: root.to_string_lossy().to_string(),
        }];
        let err = delete_model_files_at(&root, "custom-my-tagger", &custom).unwrap_err();
        assert!(
            err.to_string().contains("Cannot delete"),
            "expected refusal message, got: {err}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn truncated_partial_download_is_discarded_not_installed() {
        let dir = scratch_dir("partial-truncated");
        std::fs::write(tags_path_in(&dir), "tag_id,name,category,count\n").unwrap();
        let dest = model_path_in(&dir);
        let part = crate::comfyui::client::partial_download_path(&dest);
        std::fs::write(&part, b"half").unwrap();
        // A leftover `.part` never makes the model count as downloaded.
        assert!(!is_model_downloaded_at(&dir));

        assert!(commit_partial_download(&part, &dest, 4, Some(8)).is_err());
        assert!(!part.exists());
        assert!(!dest.exists());
        assert!(!is_model_downloaded_at(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn complete_partial_download_is_renamed_into_place() {
        let dir = scratch_dir("partial-complete");
        let dest = model_path_in(&dir);
        let part = crate::comfyui::client::partial_download_path(&dest);
        assert_eq!(part.file_name().unwrap(), "model.onnx.part");
        std::fs::write(&part, b"12345678").unwrap();
        commit_partial_download(&part, &dest, 8, Some(8)).unwrap();
        assert!(!part.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"12345678");
        // No Content-Length: nothing to compare against, still committed.
        std::fs::write(&part, b"abc").unwrap();
        let tags = tags_path_in(&dir);
        commit_partial_download(&part, &tags, 3, None).unwrap();
        assert!(is_model_downloaded_at(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }

    fn build_synthetic_nupkg(target_entry: &str, payload: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            for (name, bytes) in [
                (
                    "runtimes/win-x64/native/onnxruntime_providers_shared.dll",
                    b"wrong-shared" as &[u8],
                ),
                (
                    "runtimes/other-arch/native/libonnxruntime.so",
                    b"wrong-arch",
                ),
                (target_entry, payload),
            ] {
                if name == target_entry {
                    continue;
                }
                zw.start_file(name, opts).unwrap();
                zw.write_all(bytes).unwrap();
            }
            zw.start_file(target_entry, opts).unwrap();
            zw.write_all(payload).unwrap();
            zw.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn ort_download_sources_has_github_primary_and_nuget_fallback() {
        let sources = ort_download_sources().expect("supported test target");
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].mirror_name, "GitHub Releases");
        assert!(sources[0]
            .url
            .starts_with("https://github.com/microsoft/onnxruntime/"));
        assert_eq!(sources[1].mirror_name, "NuGet");
        assert!(sources[1]
            .url
            .starts_with("https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/"));
        assert!(matches!(sources[1].kind, OrtArchiveKind::NuGetNupkg { .. }));
    }

    #[test]
    fn extract_ort_library_from_nupkg_selects_only_target_rid_binary() {
        let dir = scratch_dir("nupkg-extract");
        let nupkg = dir.join("ort.nupkg");
        let dest = ort_library_path_in(&dir);
        let entry = "runtimes/win-x64/native/onnxruntime.dll";
        std::fs::write(&nupkg, build_synthetic_nupkg(entry, b"REAL-ORT-DLL")).unwrap();

        extract_ort_library_from_nupkg(&nupkg, entry, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"REAL-ORT-DLL");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn ort_download_falls_back_to_second_source_on_404() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = scratch_dir("ort-fallback");
        let entry_path = "runtimes/test/native/libort.bin";
        let zip_bytes = build_synthetic_nupkg(entry_path, b"FALLBACK-ORT-BYTES");

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            // Mirror 1: return 404 Not Found
            let (mut s1, _) = listener.accept().await.unwrap();
            let mut req1 = [0u8; 512];
            let _ = s1.read(&mut req1).await;
            s1.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();

            // Mirror 2: return 200 OK with synthetic nupkg zip
            let (mut s2, _) = listener.accept().await.unwrap();
            let mut req2 = [0u8; 512];
            let _ = s2.read(&mut req2).await;
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                zip_bytes.len()
            );
            s2.write_all(hdr.as_bytes()).await.unwrap();
            s2.write_all(&zip_bytes).await.unwrap();
        });

        let sources = vec![
            OrtSource {
                mirror_name: "Primary",
                url: format!("http://{addr}/missing.zip"),
                archive_name: "primary.zip",
                kind: OrtArchiveKind::NuGetNupkg { entry_path },
            },
            OrtSource {
                mirror_name: "Fallback",
                url: format!("http://{addr}/fallback.nupkg"),
                archive_name: "fallback.nupkg.zip",
                kind: OrtArchiveKind::NuGetNupkg { entry_path },
            },
        ];

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        ensure_ort_library_from_sources_with_progress(&client, &dir, &sources, |_, _, _| {})
            .await
            .unwrap();
        server.await.unwrap();

        assert_eq!(
            std::fs::read(ort_library_path_in(&dir)).unwrap(),
            b"FALLBACK-ORT-BYTES"
        );
        assert!(!dir.join("primary.zip").exists());
        assert!(!dir.join("fallback.nupkg.zip").exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
