//! Ideogram 4.6 (Ideogram AI, ComfyUI core since v0.48.0).
//!
//! Split-only 16-channel text-to-image and multi-reference Image Edit model
//! conditioned on Qwen3-VL 8B (`clip_type: "ideogram4"`) with the 32-channel
//! Flux 2 VAE (`flux2-vae.safetensors`). Upstream diffusion weights live in the
//! gated `ideogram-ai/Ideogram-4.6-dev-Comfy` repository, so `recommended` is
//! intentionally empty while the ungated encoder and VAE remain downloadable.
//!
//! Uses `BasicGuider` + `Ideogram4Scheduler` (`mu: 1.25`, `std: 2.25`,
//! `alpha: 0.25`) + `SamplerCustomAdvanced`. Image Edit pre-stretches references
//! down to multiples of 32 for `ReferenceMultiLatent` and optionally applies
//! `Ideogram46Snapback` against the unresized first reference after decode so
//! unedited pixels do not drift or lose original dimensions.

use serde_json::{json, Map, Value};

use super::{
    ArchitectureSpec, Detect, EncoderSpec, FamilySpec, ModeSpec, ModelFile, PromptStyle, Sampling,
    VaeSpec,
};
use crate::comfyui::types::GenerationParams;
use crate::templates::{insert_vae_decode, load_model_nodes, strip_lora_tags, WorkflowResult};

/// References passed to `ReferenceMultiLatent` for Ideogram 4.6 editing.
pub const MAX_REFERENCES: usize = 10;

const RESOLUTION_MULTIPLE: u32 = 32;

const ENCODER: ModelFile = ModelFile {
    filename: "qwen3vl_8b_int8_convrot.safetensors",
    url: "https://huggingface.co/Comfy-Org/Qwen-Image-2.1/resolve/main/text_encoders/qwen3vl_8b_int8_convrot.safetensors",
    category: "text_encoders",
    size: Some("~9.4 GB"),
    sha256: Some("8bfd0f6e12abf2d2d697ecc888e5e90b0d6741d6708f05799f53afa560452e8f"),
};

const VAE: ModelFile = ModelFile {
    filename: "flux2-vae.safetensors",
    url: "https://huggingface.co/Comfy-Org/flux2-klein-4B/resolve/main/split_files/vae/flux2-vae.safetensors",
    category: "vae",
    size: Some("~0.34 GB"),
    sha256: Some("868fe7b343cc8f3a19dbcfcafbc3d5f888802be3f89bd81b65b3621a066ce8f3"),
};

const NOT_A_MODEL: &[&str] = &[
    "_vae",
    "-vae",
    "controlnet",
    "lora",
    "magic_prompt",
    "magic-prompt",
    "magicprompt",
];

pub static SPEC: ArchitectureSpec = ArchitectureSpec {
    id: "ideogram46",
    label: "Ideogram 4.6",
    families: &[FamilySpec {
        family: "ideogram46",
        label: "Ideogram 4.6",
        detect: Detect {
            all_of: &[
                &["ideogram_4.6"],
                &["ideogram-4.6"],
                &["ideogram 4.6"],
                &["ideogram4.6"],
                &["ideogram_46"],
                &["ideogram-46"],
                &["ideogram46"],
            ],
            none_of: NOT_A_MODEL,
            base_models: &["ideogram 4.6"],
        },
        turbo: false,
        sampling: Some(Sampling {
            steps: 12,
            cfg: 1.0,
            sampler: "euler",
            scheduler: "simple",
            width: 1024,
            height: 1024,
        }),
        // Upstream weights live in gated `ideogram-ai/Ideogram-4.6-dev-Comfy`,
        // so direct Hub downloads are omitted here.
        recommended: &[],
        text_encoder: None,
        vae: None,
        manual_sigmas: None,
    }],
    split_only: true,
    prompt_style: PromptStyle::Natural,
    tensor_architecture: Some("ideogram46"),
    text_encoder: Some(EncoderSpec {
        clip_type: "ideogram4",
        markers: &[
            "qwen3vl_8b",
            "qwen3vl-8b",
            "qwen3-vl-8b",
            "qwen3_vl_8b",
            "qwen3vl8b",
        ],
        strict: true,
        download: Some(ENCODER),
    }),
    vae: Some(VaeSpec {
        basenames: &["flux2-vae.safetensors"],
        markers: &["flux2-vae", "flux2_vae"],
        strict: false,
        download: Some(VAE),
    }),
    model_slots: &[],
    custom_nodes: &[],
    core_nodes: &[
        "Ideogram4Scheduler",
        "ReferenceMultiLatent",
        "Ideogram46Snapback",
        "ResizeImageMaskNode",
    ],
    min_comfyui: Some("0.48.0"),
    modes: &[
        ModeSpec {
            mode: "txt2img",
            max_references: 0,
            required_files: &[],
            sampling: None,
            build: Some(build_txt2img),
        },
        ModeSpec::generic("img2img"),
        ModeSpec::generic("inpainting"),
        ModeSpec::generic("outpainting"),
        ModeSpec {
            mode: "image_edit",
            max_references: MAX_REFERENCES as u32,
            required_files: &[],
            sampling: None,
            build: Some(build_edit),
        },
    ],
    negative_prompt: false,
    resolution_multiple: RESOLUTION_MULTIPLE,
    controlnet: false,
    loader: None,
    text_encode: None,
};

fn next(next_id: &mut u32) -> String {
    let id = next_id.to_string();
    *next_id += 1;
    id
}

fn snap_side(side: u32) -> u32 {
    let clamped = side.max(RESOLUTION_MULTIPLE);
    ((clamped + RESOLUTION_MULTIPLE / 2) / RESOLUTION_MULTIPLE) * RESOLUTION_MULTIPLE
}

fn references(params: &GenerationParams) -> Vec<&str> {
    let mut refs: Vec<&str> = params
        .edit_reference_images
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if refs.is_empty() {
        if let Some(input) = params.input_image.as_deref().map(str::trim) {
            if !input.is_empty() {
                refs.push(input);
            }
        }
    }
    refs.truncate(MAX_REFERENCES);
    refs
}

fn build_txt2img(params: &GenerationParams, seed: i64) -> WorkflowResult {
    let mut workflow: Map<String, Value> = Map::new();
    let ml = load_model_nodes(&mut workflow, 1, params);
    let mut next_id = ml.next_id;
    let model_source = ml.model_source;
    let clip_source = ml.clip_source;
    let vae_source = ml.vae_source;

    let width = snap_side(if params.width > 0 { params.width } else { 1024 });
    let height = snap_side(if params.height > 0 {
        params.height
    } else {
        1024
    });

    let pos_id = next(&mut next_id);
    workflow.insert(
        pos_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_source.0, clip_source.1],
                "text": strip_lora_tags(&params.positive_prompt),
            }
        }),
    );

    let guider_id = next(&mut next_id);
    workflow.insert(
        guider_id.clone(),
        json!({
            "class_type": "BasicGuider",
            "inputs": {
                "model": [model_source.0, model_source.1],
                "conditioning": [pos_id, 0],
            }
        }),
    );

    let sched_id = next(&mut next_id);
    workflow.insert(
        sched_id.clone(),
        json!({
            "class_type": "Ideogram4Scheduler",
            "inputs": {
                "steps": params.steps.max(1),
                "width": width,
                "height": height,
                "mu": 1.25,
                "std": 2.25,
                "alpha": 0.25,
            }
        }),
    );

    let ks_id = next(&mut next_id);
    workflow.insert(
        ks_id.clone(),
        json!({
            "class_type": "KSamplerSelect",
            "inputs": {
                "sampler_name": params.sampler_name,
            }
        }),
    );

    let noise_id = next(&mut next_id);
    workflow.insert(
        noise_id.clone(),
        json!({
            "class_type": "RandomNoise",
            "inputs": {
                "noise_seed": seed,
            }
        }),
    );

    let latent_id = next(&mut next_id);
    workflow.insert(
        latent_id.clone(),
        json!({
            "class_type": "EmptyFlux2LatentImage",
            "inputs": {
                "width": width,
                "height": height,
                "batch_size": params.batch_size.max(1),
            }
        }),
    );

    let sampler_id = next(&mut next_id);
    workflow.insert(
        sampler_id.clone(),
        json!({
            "class_type": "SamplerCustomAdvanced",
            "inputs": {
                "noise": [noise_id, 0],
                "guider": [guider_id, 0],
                "sampler": [ks_id, 0],
                "sigmas": [sched_id, 0],
                "latent_image": [latent_id, 0],
            }
        }),
    );

    let (decode_id, next_id) =
        insert_vae_decode(&mut workflow, next_id, &sampler_id, &vae_source, params);

    WorkflowResult {
        workflow,
        next_id,
        image_output: (decode_id, 0),
        model_source,
        clip_source,
        positive_source: (pos_id.clone(), 0),
        negative_source: (pos_id, 0),
        vae_source,
        sampler_id,
        refiner_model_source: None,
        base_sources: Some(ml.base),
    }
}

fn build_edit(params: &GenerationParams, seed: i64) -> WorkflowResult {
    let mut workflow: Map<String, Value> = Map::new();
    let ml = load_model_nodes(&mut workflow, 1, params);
    let mut next_id = ml.next_id;
    let model_source = ml.model_source;
    let clip_source = ml.clip_source;
    let vae_source = ml.vae_source;

    let pos_id = next(&mut next_id);
    workflow.insert(
        pos_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_source.0, clip_source.1],
                "text": strip_lora_tags(&params.positive_prompt),
            }
        }),
    );

    let mut ref_inputs = Map::new();
    ref_inputs.insert("positive".into(), json!([pos_id, 0]));
    ref_inputs.insert("vae".into(), json!([vae_source.0, vae_source.1]));
    ref_inputs.insert("resolution".into(), json!("keep resolution"));

    let mut first_raw_load_id: Option<String> = None;
    for (index, image) in references(params).into_iter().enumerate() {
        let load_id = next(&mut next_id);
        workflow.insert(
            load_id.clone(),
            json!({"class_type": "LoadImage", "inputs": {"image": image}}),
        );
        if index == 0 {
            first_raw_load_id = Some(load_id.clone());
        }
        let resize_id = next(&mut next_id);
        workflow.insert(
            resize_id.clone(),
            json!({
                "class_type": "ResizeImageMaskNode",
                "inputs": {
                    "input": [load_id, 0],
                    "resize_type": "stretch to multiple",
                    "resize_type.multiple": RESOLUTION_MULTIPLE,
                    "scale_method": "lanczos",
                }
            }),
        );
        ref_inputs.insert(format!("images.image{index}"), json!([resize_id, 0]));
    }

    let ref_id = next(&mut next_id);
    workflow.insert(
        ref_id.clone(),
        json!({
            "class_type": "ReferenceMultiLatent",
            "inputs": Value::Object(ref_inputs),
        }),
    );

    let mut latent = (ref_id.clone(), 2u32);
    if params.batch_size > 1 {
        let repeat_id = next(&mut next_id);
        workflow.insert(
            repeat_id.clone(),
            json!({
                "class_type": "RepeatLatentBatch",
                "inputs": {
                    "samples": [latent.0, latent.1],
                    "amount": params.batch_size,
                }
            }),
        );
        latent = (repeat_id, 0);
    }

    let guider_id = next(&mut next_id);
    workflow.insert(
        guider_id.clone(),
        json!({
            "class_type": "BasicGuider",
            "inputs": {
                "model": [model_source.0, model_source.1],
                "conditioning": [ref_id, 0],
            }
        }),
    );

    let sched_width = if params.width > 0 {
        snap_side(params.width)
    } else {
        1024
    };
    let sched_height = if params.height > 0 {
        snap_side(params.height)
    } else {
        1024
    };

    let sched_id = next(&mut next_id);
    workflow.insert(
        sched_id.clone(),
        json!({
            "class_type": "Ideogram4Scheduler",
            "inputs": {
                "steps": params.steps.max(1),
                "width": sched_width,
                "height": sched_height,
                "mu": 1.25,
                "std": 2.25,
                "alpha": 0.25,
            }
        }),
    );

    let ks_id = next(&mut next_id);
    workflow.insert(
        ks_id.clone(),
        json!({
            "class_type": "KSamplerSelect",
            "inputs": {
                "sampler_name": params.sampler_name,
            }
        }),
    );

    let noise_id = next(&mut next_id);
    workflow.insert(
        noise_id.clone(),
        json!({
            "class_type": "RandomNoise",
            "inputs": {
                "noise_seed": seed,
            }
        }),
    );

    let sampler_id = next(&mut next_id);
    workflow.insert(
        sampler_id.clone(),
        json!({
            "class_type": "SamplerCustomAdvanced",
            "inputs": {
                "noise": [noise_id, 0],
                "guider": [guider_id, 0],
                "sampler": [ks_id, 0],
                "sigmas": [sched_id, 0],
                "latent_image": [latent.0, latent.1],
            }
        }),
    );

    let (decode_id, mut next_id) =
        insert_vae_decode(&mut workflow, next_id, &sampler_id, &vae_source, params);

    let image_output = if params.ideogram_snapback {
        if let Some(orig_load_id) = first_raw_load_id {
            let snapback_id = next(&mut next_id);
            workflow.insert(
                snapback_id.clone(),
                json!({
                    "class_type": "Ideogram46Snapback",
                    "inputs": {
                        "image": [decode_id, 0],
                        "reference": [orig_load_id, 0],
                        "change_threshold": 15.0,
                        "blur": 8.0,
                        "feather": 60.0,
                        "shade_match": true,
                    }
                }),
            );
            (snapback_id, 0)
        } else {
            (decode_id, 0)
        }
    } else {
        (decode_id, 0)
    };

    WorkflowResult {
        workflow,
        next_id,
        image_output,
        model_source,
        clip_source,
        positive_source: (ref_id.clone(), 0),
        negative_source: (ref_id, 1),
        vae_source,
        sampler_id,
        refiner_model_source: None,
        base_sources: Some(ml.base),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architectures;

    fn params(mode: &str) -> GenerationParams {
        GenerationParams {
            mode: mode.into(),
            model_architecture: "ideogram46".into(),
            use_split_model: true,
            diffusion_model: Some("ideogram_4.6_int8_convrot.safetensors".into()),
            clip_model: Some("qwen3vl_8b_int8_convrot.safetensors".into()),
            clip_type: Some("ideogram4".into()),
            vae: Some("flux2-vae.safetensors".into()),
            positive_prompt: "a handwritten sign saying OPEN".into(),
            sampler_name: "euler".into(),
            scheduler: "simple".into(),
            steps: 12,
            cfg: 1.0,
            width: 1024,
            height: 1024,
            batch_size: 1,
            denoise: 1.0,
            ideogram_snapback: true,
            ..Default::default()
        }
    }

    fn nodes<'a>(workflow: &'a Value, class: &str) -> Vec<&'a Value> {
        workflow
            .as_object()
            .unwrap()
            .values()
            .filter(|n| n["class_type"] == class)
            .collect()
    }

    #[test]
    fn detection_tells_ideogram_46_from_legacy_4() {
        for (name, family) in [
            ("ideogram_4.6_int8_convrot.safetensors", Some("ideogram46")),
            ("ideogram_4.6_bf16.safetensors", Some("ideogram46")),
            ("Ideogram-4.6-Custom.safetensors", Some("ideogram46")),
            ("Ideogram 4.6", Some("ideogram46")),
            ("ideogram_4.6_magic_prompt_lora.safetensors", None),
            ("ideogram4_bf16.safetensors", None),
        ] {
            assert_eq!(architectures::family_from_text(name), family, "{name}");
        }
        assert_eq!(
            architectures::family_from_tensor_architecture("ideogram46"),
            Some("ideogram46")
        );
    }

    #[test]
    fn pairs_qwen3_vl_8b_encoder_and_flux2_vae() {
        let encoders = vec![
            "qwen3vl_4b_fp8_scaled.safetensors".to_string(),
            "qwen3vl_8b_int8_convrot.safetensors".to_string(),
        ];
        assert_eq!(
            architectures::recommended_clip("ideogram46", &encoders),
            Some((
                Some("qwen3vl_8b_int8_convrot.safetensors".into()),
                "ideogram4"
            ))
        );
        assert_eq!(
            architectures::recommended_clip("ideogram46", &encoders[..1]),
            Some((None, "ideogram4"))
        );
        let vaes = vec!["flux2-vae.safetensors".to_string()];
        assert_eq!(
            architectures::recommended_vae("ideogram46", &vaes),
            Some(Some("flux2-vae.safetensors".into()))
        );
    }

    #[test]
    fn txt2img_uses_basic_guider_ideogram_scheduler_and_rewires_sparse_attention() {
        let mut p = params("txt2img");
        p.sparse_attention = "spark-attn".into();
        let workflow = crate::templates::build_workflow(&p, 42, false);

        assert!(nodes(&workflow, "KSampler").is_empty());
        assert!(nodes(&workflow, "CFGGuider").is_empty());
        assert_eq!(nodes(&workflow, "SamplerCustomAdvanced").len(), 1);
        assert_eq!(nodes(&workflow, "BasicGuider").len(), 1);
        assert_eq!(nodes(&workflow, "EmptyFlux2LatentImage").len(), 1);
        assert_eq!(nodes(&workflow, "BlockSparseAttention").len(), 1);

        let sched = &nodes(&workflow, "Ideogram4Scheduler")[0]["inputs"];
        assert_eq!(sched["steps"], 12);
        assert_eq!(sched["mu"], 1.25);
        assert_eq!(sched["std"], 2.25);
        assert_eq!(sched["alpha"], 0.25);

        let sparse_id = workflow
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, v)| v["class_type"] == "BlockSparseAttention")
            .unwrap()
            .0;
        let guider = &nodes(&workflow, "BasicGuider")[0]["inputs"];
        assert_eq!(guider["model"], json!([sparse_id, 0]));
    }

    #[test]
    fn edit_resizes_to_32_uses_zero_based_keys_and_snaps_back_to_original() {
        let mut p = params("image_edit");
        p.edit_reference_images = vec!["first.png".into(), "second.png".into()];
        p.batch_size = 2;
        let workflow = crate::templates::build_workflow(&p, 7, false);

        let loads: Vec<(&String, &Value)> = workflow
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, v)| v["class_type"] == "LoadImage")
            .collect();
        assert_eq!(loads.len(), 2);
        let first_load_id = loads
            .iter()
            .find(|(_, v)| v["inputs"]["image"] == "first.png")
            .unwrap()
            .0;

        let resizes = nodes(&workflow, "ResizeImageMaskNode");
        assert_eq!(resizes.len(), 2);
        assert_eq!(resizes[0]["inputs"]["resize_type"], "stretch to multiple");
        assert_eq!(resizes[0]["inputs"]["resize_type.multiple"], 32);

        let rml = &nodes(&workflow, "ReferenceMultiLatent")[0]["inputs"];
        assert_eq!(rml["resolution"], "keep resolution");
        assert!(rml.get("images.image0").is_some());
        assert!(rml.get("images.image1").is_some());
        assert!(rml.get("images.image_1").is_none());

        assert_eq!(nodes(&workflow, "RepeatLatentBatch").len(), 1);
        let snapback = &nodes(&workflow, "Ideogram46Snapback")[0]["inputs"];
        assert_eq!(snapback["reference"], json!([first_load_id, 0]));
        assert_eq!(snapback["change_threshold"], 15.0);
        assert_eq!(snapback["feather"], 60.0);
        assert_eq!(snapback["shade_match"], true);

        p.ideogram_snapback = false;
        let no_snap = crate::templates::build_workflow(&p, 7, false);
        assert!(nodes(&no_snap, "Ideogram46Snapback").is_empty());
    }

    #[test]
    fn ideogram_snapback_serde_defaults_to_true() {
        let mut base = serde_json::to_value(GenerationParams::default()).unwrap();
        let obj = base.as_object_mut().unwrap();
        obj.remove("ideogram_snapback");
        let defaulted: GenerationParams = serde_json::from_value(base.clone()).unwrap();
        assert!(defaulted.ideogram_snapback);
        base["ideogram_snapback"] = json!(false);
        let disabled: GenerationParams = serde_json::from_value(base).unwrap();
        assert!(!disabled.ideogram_snapback);
    }
}
