//! HiDream-O1 Image (HiDream.ai, MIT, ComfyUI core since v0.45.0).
//!
//! 8B Pixel-level Unified Transformer (UiT) checkpoint (`CheckpointLoaderSimple`)
//! that runs txt2img and image editing (up to 10 references via
//! `HiDreamO1ReferenceImages`) in pixel-space 3-channel latents
//! (`EmptyHiDreamO1LatentImage`, step 32). `CheckpointLoaderSimple` supplies
//! the model, tokenizer/encoder stub, and pixel-space `VAEDecode` converter.

use serde_json::{json, Map, Value};

use super::{
    ArchitectureSpec, Detect, FamilySpec, ModeSpec, ModelFile, PromptStyle, RecommendedModel,
    Sampling,
};
use crate::comfyui::types::GenerationParams;
use crate::templates::{insert_vae_decode, load_model_nodes, strip_lora_tags, WorkflowResult};

pub const CANVAS_MULTIPLE: u32 = 32;
pub const MAX_REFERENCES: usize = 10;

const EDIT_MIN_MEGAPIXELS: f64 = 1.0;
const EDIT_MAX_MEGAPIXELS: f64 = 4.2;

const DEV_NAME_MARKERS: &[&[&str]] = &[
    &["hidream", "o1", "dev"],
    &["hidream_o1", "dev"],
    &["hidream-o1", "dev"],
    &["hidreamo1", "dev"],
];

const BASE_NAME_MARKERS: &[&[&str]] = &[
    &["hidream", "o1"],
    &["hidream_o1"],
    &["hidream-o1"],
    &["hidreamo1"],
];

const NOT_A_DEV_MODEL: &[&str] = &["i1", "sensenova", "lora", "_pe", "-pe", "vae", "clip"];
const NOT_A_BASE_MODEL: &[&str] = &[
    "dev",
    "i1",
    "sensenova",
    "lora",
    "_pe",
    "-pe",
    "vae",
    "clip",
];

pub static SPEC: ArchitectureSpec = ArchitectureSpec {
    id: "hidream_o1",
    label: "HiDream-O1",
    // Dev before Base: Base omits "dev" via none_of, and specific variants come first.
    families: &[
        FamilySpec {
            family: "hidreamo1dev",
            label: "HiDream-O1 Dev",
            detect: Detect {
                all_of: DEV_NAME_MARKERS,
                none_of: NOT_A_DEV_MODEL,
                base_models: &["hidream-o1 dev", "hidream o1 dev"],
            },
            turbo: true,
            sampling: Some(Sampling {
                steps: 20,
                cfg: 1.0,
                sampler: "euler",
                scheduler: "simple",
                width: 2048,
                height: 2048,
            }),
            recommended: &[
                RecommendedModel {
                    label: "HiDream-O1 Image Dev (FP8)",
                    size: "~8.1 GB",
                    diffusion_model: ModelFile {
                        filename: "hidream_o1_image_dev_fp8_scaled.safetensors",
                        url: "https://huggingface.co/Comfy-Org/HiDream-O1-Image/resolve/main/checkpoints/hidream_o1_image_dev_fp8_scaled.safetensors",
                        category: "checkpoints",
                        size: Some("~8.1 GB"),
                        sha256: Some(
                            "7cbf53a475e0a13f92f2ec08bcffdb9b9de4305ef3b6f35cdd784d09dcd8d0cc",
                        ),
                    },
                    min_compute_capability: None,
                },
                RecommendedModel {
                    label: "HiDream-O1 Image Dev (BF16)",
                    size: "~16.4 GB",
                    diffusion_model: ModelFile {
                        filename: "hidream_o1_image_dev_bf16.safetensors",
                        url: "https://huggingface.co/Comfy-Org/HiDream-O1-Image/resolve/main/checkpoints/hidream_o1_image_dev_bf16.safetensors",
                        category: "checkpoints",
                        size: Some("~16.4 GB"),
                        sha256: Some(
                            "cede93912730dd046fd39a20af008344a7dce75dafabd16e419a222c3e504051",
                        ),
                    },
                    min_compute_capability: None,
                },
            ],
            text_encoder: None,
            vae: None,
            manual_sigmas: None,
        },
        FamilySpec {
            family: "hidreamo1",
            label: "HiDream-O1 Base",
            detect: Detect {
                all_of: BASE_NAME_MARKERS,
                none_of: NOT_A_BASE_MODEL,
                base_models: &["hidream-o1", "hidream o1", "hidream-o1 base"],
            },
            turbo: false,
            sampling: Some(Sampling {
                steps: 30,
                cfg: 4.0,
                sampler: "euler",
                scheduler: "simple",
                width: 2048,
                height: 2048,
            }),
            recommended: &[
                RecommendedModel {
                    label: "HiDream-O1 Image Base (FP8)",
                    size: "~8.1 GB",
                    diffusion_model: ModelFile {
                        filename: "hidream_o1_image_fp8_scaled.safetensors",
                        url: "https://huggingface.co/Comfy-Org/HiDream-O1-Image/resolve/main/checkpoints/hidream_o1_image_fp8_scaled.safetensors",
                        category: "checkpoints",
                        size: Some("~8.1 GB"),
                        sha256: Some(
                            "05ad98bc4a94557697f31b839f6dbf6dba293a353d9e3c52eef7818b5802d206",
                        ),
                    },
                    min_compute_capability: None,
                },
                RecommendedModel {
                    label: "HiDream-O1 Image Base (BF16)",
                    size: "~16.4 GB",
                    diffusion_model: ModelFile {
                        filename: "hidream_o1_image_bf16.safetensors",
                        url: "https://huggingface.co/Comfy-Org/HiDream-O1-Image/resolve/main/checkpoints/hidream_o1_image_bf16.safetensors",
                        category: "checkpoints",
                        size: Some("~16.4 GB"),
                        sha256: Some(
                            "0520134a47e5b2bacea25804b2a6021413eb95945344b5a953aa14170edff1aa",
                        ),
                    },
                    min_compute_capability: None,
                },
            ],
            text_encoder: None,
            vae: None,
            manual_sigmas: None,
        },
    ],
    split_only: false,
    prompt_style: PromptStyle::Natural,
    tensor_architecture: None,
    text_encoder: None,
    vae: None,
    model_slots: &[],
    custom_nodes: &[],
    core_nodes: &["EmptyHiDreamO1LatentImage", "HiDreamO1ReferenceImages"],
    min_comfyui: Some("0.45.0"),
    int8_fast_model_type: None,
    modes: &[
        ModeSpec {
            mode: "txt2img",
            max_references: 0,
            required_files: &[],
            sampling: None,
            build: Some(build_txt2img),
        },
        ModeSpec {
            mode: "image_edit",
            max_references: MAX_REFERENCES as u32,
            required_files: &[],
            sampling: None,
            build: Some(build_edit),
        },
    ],
    negative_prompt: true,
    resolution_multiple: CANVAS_MULTIPLE,
    controlnet: false,
    loader: None,
    text_encode: None,
};

fn take_id(next_id: &mut u32) -> String {
    let id = next_id.to_string();
    *next_id += 1;
    id
}

/// Round to a multiple of 32 within `EmptyHiDreamO1LatentImage` bounds (`64..=4096`).
pub fn snap_side(side: u32) -> u32 {
    (((side.max(CANVAS_MULTIPLE) + CANVAS_MULTIPLE / 2) / CANVAS_MULTIPLE) * CANVAS_MULTIPLE)
        .clamp(64, 4096)
}

fn edit_megapixels(params: &GenerationParams) -> f64 {
    let area = f64::from(params.width) * f64::from(params.height) / (1024.0 * 1024.0);
    let mp = if area > 0.0 { area } else { 4.0 };
    (mp.clamp(EDIT_MIN_MEGAPIXELS, EDIT_MAX_MEGAPIXELS) * 100.0).round() / 100.0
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

fn load_references(
    workflow: &mut Map<String, Value>,
    next_id: &mut u32,
    refs: &[&str],
    megapixels: f64,
) -> (Vec<(String, u32)>, String) {
    let mut links = Vec::new();
    let mut size_id = String::new();
    for (index, image) in refs.iter().enumerate() {
        let load_id = take_id(next_id);
        workflow.insert(
            load_id.clone(),
            json!({ "class_type": "LoadImage", "inputs": { "image": image } }),
        );
        if index == 0 {
            let scale_id = take_id(next_id);
            workflow.insert(
                scale_id.clone(),
                json!({
                    "class_type": "ImageScaleToTotalPixels",
                    "inputs": {
                        "image": [load_id, 0],
                        "upscale_method": "area",
                        "megapixels": megapixels,
                        "resolution_steps": CANVAS_MULTIPLE
                    }
                }),
            );
            size_id = take_id(next_id);
            workflow.insert(
                size_id.clone(),
                json!({ "class_type": "GetImageSize", "inputs": { "image": [scale_id, 0] } }),
            );
            links.push((scale_id, 0));
        } else {
            links.push((load_id, 0));
        }
    }
    (links, size_id)
}

fn build_txt2img(params: &GenerationParams, seed: i64) -> WorkflowResult {
    build_graph(params, seed, false)
}

fn build_edit(params: &GenerationParams, seed: i64) -> WorkflowResult {
    build_graph(params, seed, true)
}

fn build_graph(params: &GenerationParams, seed: i64, is_edit: bool) -> WorkflowResult {
    let mut workflow: Map<String, Value> = Map::new();
    let ml = load_model_nodes(&mut workflow, 1, params);
    let mut next_id = ml.next_id;
    let model_source = ml.model_source;
    let clip_source = ml.clip_source;
    let vae_source = ml.vae_source;

    let raw_pos_id = take_id(&mut next_id);
    workflow.insert(
        raw_pos_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_source.0, clip_source.1],
                "text": strip_lora_tags(&params.positive_prompt)
            }
        }),
    );

    let raw_neg_id = take_id(&mut next_id);
    workflow.insert(
        raw_neg_id.clone(),
        json!({
            "class_type": "CLIPTextEncode",
            "inputs": {
                "clip": [clip_source.0, clip_source.1],
                "text": strip_lora_tags(&params.negative_prompt)
            }
        }),
    );

    let (cond_pos, cond_neg, size_id) = if is_edit {
        let refs = references(params);
        let (images, size_id) =
            load_references(&mut workflow, &mut next_id, &refs, edit_megapixels(params));
        let ref_node_id = take_id(&mut next_id);
        let mut inputs = Map::new();
        inputs.insert("positive".into(), json!([raw_pos_id, 0]));
        inputs.insert("negative".into(), json!([raw_neg_id, 0]));
        for (index, img) in images.iter().enumerate() {
            inputs.insert(format!("images.image_{}", index + 1), json!([img.0, img.1]));
        }
        workflow.insert(
            ref_node_id.clone(),
            json!({ "class_type": "HiDreamO1ReferenceImages", "inputs": Value::Object(inputs) }),
        );
        ((ref_node_id.clone(), 0), (ref_node_id, 1), size_id)
    } else {
        ((raw_pos_id, 0), (raw_neg_id, 0), String::new())
    };

    let (width, height) = if size_id.is_empty() {
        (
            json!(snap_side(params.width)),
            json!(snap_side(params.height)),
        )
    } else {
        (json!([size_id, 0]), json!([size_id, 1]))
    };

    let empty_latent_id = take_id(&mut next_id);
    workflow.insert(
        empty_latent_id.clone(),
        json!({
            "class_type": "EmptyHiDreamO1LatentImage",
            "inputs": {
                "width": width,
                "height": height,
                "batch_size": params.batch_size.max(1)
            }
        }),
    );

    let sampler_id = take_id(&mut next_id);
    workflow.insert(
        sampler_id.clone(),
        json!({
            "class_type": "KSampler",
            "inputs": {
                "model": [model_source.0, model_source.1],
                "positive": [cond_pos.0, cond_pos.1],
                "negative": [cond_neg.0, cond_neg.1],
                "latent_image": [empty_latent_id, 0],
                "seed": seed,
                "steps": params.steps,
                "cfg": params.cfg,
                "sampler_name": params.sampler_name,
                "scheduler": params.scheduler,
                "denoise": 1.0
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
        positive_source: cond_pos,
        negative_source: cond_neg,
        vae_source,
        sampler_id,
        refiner_model_source: None,
        base_sources: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architectures;

    fn base_params(mode: &str, family: &str) -> GenerationParams {
        let dev = family == "hidreamo1dev";
        GenerationParams {
            mode: mode.into(),
            checkpoint: if dev {
                "hidream_o1_image_dev_fp8_scaled.safetensors".into()
            } else {
                "hidream_o1_image_fp8_scaled.safetensors".into()
            },
            model_architecture: family.into(),
            positive_prompt: "a crisp studio photograph of a porcelain teapot".into(),
            negative_prompt: "blurry, watermark".into(),
            steps: if dev { 20 } else { 30 },
            cfg: if dev { 1.0 } else { 4.0 },
            sampler_name: "euler".into(),
            scheduler: "simple".into(),
            width: 2048,
            height: 2048,
            batch_size: 1,
            denoise: 1.0,
            output_format: "png".into(),
            output_bit_depth: "8bit".into(),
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

    fn node<'a>(workflow: &'a Value, link: &Value) -> &'a Value {
        &workflow[link[0].as_str().unwrap()]
    }

    #[test]
    fn detection_tells_dev_from_base_and_skips_i1_and_sensenova() {
        for (name, family) in [
            (
                "hidream_o1_image_dev_fp8_scaled.safetensors",
                Some("hidreamo1dev"),
            ),
            (
                "hidream_o1_image_dev_bf16.safetensors",
                Some("hidreamo1dev"),
            ),
            (
                "hidream-o1-image-dev-mxfp8.safetensors",
                Some("hidreamo1dev"),
            ),
            ("HiDreamO1-Dev-Q8_0.gguf", Some("hidreamo1dev")),
            ("hidream-o1 dev", Some("hidreamo1dev")),
            ("HiDream O1 Dev", Some("hidreamo1dev")),
            ("hidream_o1_image_fp8_scaled.safetensors", Some("hidreamo1")),
            ("hidream_o1_image_bf16.safetensors", Some("hidreamo1")),
            ("hidream-o1-image-mxfp8.safetensors", Some("hidreamo1")),
            ("HiDreamO1-Base.safetensors", Some("hidreamo1")),
            ("hidream-o1", Some("hidreamo1")),
            ("HiDream O1 Base", Some("hidreamo1")),
            // Exclusions: legacy HiDream-I1, SenseNova, LoRAs/VAEs/CLIPs.
            ("hidream_i1_dev_fp8.safetensors", None),
            ("hidream_i1_full_bf16.safetensors", None),
            ("hidream_o1_i1_merge.safetensors", None),
            (
                "sensenova_u1.6_8b_mot_int8_convrot.safetensors",
                Some("sensenova_u16"),
            ),
            ("hidream_o1_lora_v1.safetensors", None),
            ("hidream_o1_vae.safetensors", None),
            ("hidream_o1_clip.safetensors", None),
        ] {
            assert_eq!(architectures::family_from_text(name), family, "{name}");
        }
    }

    #[test]
    fn snaps_dimensions_to_32_px_steps_and_validates_modes() {
        assert_eq!(snap_side(2048), 2048);
        assert_eq!(snap_side(2000), 2016);
        assert_eq!(snap_side(1999), 1984);
        assert_eq!(snap_side(16), 64);
        assert_eq!(snap_side(5000), 4096);

        assert!(architectures::validate(&base_params("txt2img", "hidreamo1")).is_ok());
        assert!(architectures::validate(&base_params("txt2img", "hidreamo1dev")).is_ok());
        assert!(architectures::validate(&base_params("img2img", "hidreamo1")).is_err());

        let mut edit = base_params("image_edit", "hidreamo1dev");
        edit.edit_reference_images = (0..MAX_REFERENCES).map(|i| format!("ref{i}.png")).collect();
        assert!(architectures::validate(&edit).is_ok());
        edit.edit_reference_images.push("extra.png".into());
        assert!(architectures::validate(&edit).is_err());
    }

    #[test]
    fn txt2img_graph_uses_checkpoint_clip_encode_pixel_latent_and_vae_decode() {
        let mut params = base_params("txt2img", "hidreamo1");
        params.width = 2000;
        params.height = 1500;
        let wf = crate::templates::build_workflow(&params, 42, false);

        let ckpt = nodes(&wf, "CheckpointLoaderSimple");
        assert_eq!(ckpt.len(), 1);
        assert_eq!(
            ckpt[0]["inputs"]["ckpt_name"],
            "hidream_o1_image_fp8_scaled.safetensors"
        );
        assert!(nodes(&wf, "SenseNovaConditioning").is_empty());
        assert!(nodes(&wf, "HiDreamO1ReferenceImages").is_empty());

        let latent = nodes(&wf, "EmptyHiDreamO1LatentImage");
        assert_eq!(latent.len(), 1);
        assert_eq!(latent[0]["inputs"]["width"], 2016);
        assert_eq!(latent[0]["inputs"]["height"], 1504);

        let sampler = nodes(&wf, "KSampler")[0];
        assert_eq!(sampler["inputs"]["seed"], 42);
        assert_eq!(
            node(&wf, &sampler["inputs"]["positive"])["class_type"],
            "CLIPTextEncode"
        );
        assert_eq!(
            node(&wf, &sampler["inputs"]["negative"])["class_type"],
            "CLIPTextEncode"
        );

        let decode = nodes(&wf, "VAEDecode");
        assert_eq!(decode.len(), 1);
        assert_eq!(
            node(&wf, &decode[0]["inputs"]["vae"])["class_type"],
            "CheckpointLoaderSimple"
        );
        assert_eq!(decode[0]["inputs"]["vae"][1], 2);
    }

    #[test]
    fn image_edit_graph_wires_hidream_o1_references_and_32_px_scale() {
        let mut params = base_params("image_edit", "hidreamo1dev");
        params.edit_reference_images = vec!["first.png".into(), "".into(), "second.png".into()];
        let wf = crate::templates::build_workflow(&params, 7, false);

        let ref_nodes = nodes(&wf, "HiDreamO1ReferenceImages");
        assert_eq!(ref_nodes.len(), 1);
        let ref_inputs = &ref_nodes[0]["inputs"];
        assert_eq!(
            node(&wf, &ref_inputs["images.image_1"])["class_type"],
            "ImageScaleToTotalPixels"
        );
        assert_eq!(
            node(&wf, &ref_inputs["images.image_2"])["class_type"],
            "LoadImage"
        );
        assert!(ref_inputs.get("images.image_3").is_none());

        let scale = node(&wf, &ref_inputs["images.image_1"]);
        assert_eq!(scale["inputs"]["resolution_steps"], 32);

        let sampler = nodes(&wf, "KSampler")[0];
        assert_eq!(
            node(&wf, &sampler["inputs"]["positive"])["class_type"],
            "HiDreamO1ReferenceImages"
        );
        assert_eq!(
            node(&wf, &sampler["inputs"]["negative"])["class_type"],
            "HiDreamO1ReferenceImages"
        );

        let latent = nodes(&wf, "EmptyHiDreamO1LatentImage")[0];
        assert_eq!(
            node(&wf, &latent["inputs"]["width"])["class_type"],
            "GetImageSize"
        );
    }
}
