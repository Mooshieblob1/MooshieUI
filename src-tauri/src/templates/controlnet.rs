use serde_json::{json, Map, Value};

use super::WorkflowResult;
use crate::comfyui::types::{ControlNetParam, GenerationParams};

pub const MAX_CONTROLNET_SLOTS: usize = 4;

/// Count enabled ControlNet slots before capping, so validation can reject > MAX_CONTROLNET_SLOTS.
pub fn raw_enabled_controlnet_count(params: &GenerationParams) -> usize {
    if !params.controlnets.is_empty() {
        params.controlnets.iter().filter(|cn| cn.enabled).count()
    } else {
        usize::from(params.controlnet.as_ref().is_some_and(|cn| cn.enabled))
    }
}

/// Return enabled ControlNet parameters (up to 4 layers).
/// Uses `params.controlnets` when non-empty, otherwise falls back to legacy `params.controlnet`.
pub fn active_controlnets(params: &GenerationParams) -> Vec<&ControlNetParam> {
    if !params.controlnets.is_empty() {
        params
            .controlnets
            .iter()
            .filter(|cn| cn.enabled)
            .take(MAX_CONTROLNET_SLOTS)
            .collect()
    } else {
        params.controlnet.iter().filter(|cn| cn.enabled).collect()
    }
}

/// Inject ControlNet nodes into an existing workflow.
/// Rewires positive_source and negative_source so downstream nodes
/// (KSampler, upscale) automatically use the ControlNet-conditioned output.
pub fn inject_controlnet(result: &mut WorkflowResult, params: &ControlNetParam) {
    let next_id = &mut result.next_id;
    let workflow = &mut result.workflow;

    // 1. LoadImage — the control/reference image
    let load_img_id = next_id.to_string();
    workflow.insert(
        load_img_id.clone(),
        json!({
            "class_type": "LoadImage",
            "inputs": {
                "image": params.image.as_deref().unwrap_or("")
            }
        }),
    );
    *next_id += 1;

    // 2. Preprocessor (optional — only when a preset with preprocessing is selected)
    let image_source: (String, u32) = if let Some(ref preprocessor) = params.preprocessor {
        let trimmed = preprocessor.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("none") {
            let preprocess_id = next_id.to_string();
            workflow.insert(
                preprocess_id.clone(),
                json!({
                    "class_type": trimmed,
                    "inputs": preprocessor_inputs(trimmed, &load_img_id, 0)
                }),
            );
            *next_id += 1;
            (preprocess_id, 0)
        } else {
            (load_img_id, 0)
        }
    } else {
        (load_img_id, 0)
    };

    // 3. ControlNetLoader
    let cn_loader_id = next_id.to_string();
    workflow.insert(
        cn_loader_id.clone(),
        json!({
            "class_type": "ControlNetLoader",
            "inputs": {
                "control_net_name": params.controlnet_model.as_deref().unwrap_or("")
            }
        }),
    );
    *next_id += 1;

    // 4. ControlNetApplyAdvanced — rewires positive/negative conditioning
    //    Outputs: slot 0 = positive, slot 1 = negative
    let cn_apply_id = next_id.to_string();
    workflow.insert(
        cn_apply_id.clone(),
        json!({
            "class_type": "ControlNetApplyAdvanced",
            "inputs": {
                "positive": [result.positive_source.0.clone(), result.positive_source.1],
                "negative": [result.negative_source.0.clone(), result.negative_source.1],
                "control_net": [cn_loader_id, 0],
                "image": [image_source.0, image_source.1],
                "strength": params.strength,
                "start_percent": params.start_percent,
                "end_percent": params.end_percent
            }
        }),
    );
    *next_id += 1;

    // Update sources so KSampler (and upscale) use ControlNet output
    result.positive_source = (cn_apply_id.clone(), 0);
    result.negative_source = (cn_apply_id, 1);
}

/// Inject Anima ControlNet-LLLite. Unlike standard ControlNet, the LLLite node
/// patches MODEL and returns MODEL, so it rewires the sampler's model input
/// rather than the conditioning.
///
/// Targets ComfyUI core's `ModelPatchLoader` -> `AnimaLLLiteApply` pair
/// (`comfy_extras/nodes_model_patch.py`, core since v0.29.0). Core registers
/// `AnimaLLLiteApply` under the same class name as kohya-ss/ComfyUI-Anima-LLLite
/// and wins that collision (`load_custom_node` ignores custom classes that
/// shadow core ones), so the third-party signature (`lllite_name` naming a file
/// in `models/controlnet/`, plus `preserve_wrapper`) is unreachable and was
/// failing validation with `required_input_missing: model_patch` (#522).
/// Weights now load through `ModelPatchLoader` from `models/model_patches/`.
pub fn inject_anima_lllite(
    result: &mut WorkflowResult,
    params: &ControlNetParam,
    mask_image: Option<&str>,
) {
    let model_source = current_sampler_model_source(result);
    let next_id = &mut result.next_id;
    let workflow = &mut result.workflow;

    let load_img_id = next_id.to_string();
    workflow.insert(
        load_img_id.clone(),
        json!({
            "class_type": "LoadImage",
            "inputs": {
                "image": params.image.as_deref().unwrap_or("")
            }
        }),
    );
    *next_id += 1;

    let image_source: (String, u32) = if let Some(ref preprocessor) = params.preprocessor {
        let trimmed = preprocessor.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("none") {
            let preprocess_id = next_id.to_string();
            workflow.insert(
                preprocess_id.clone(),
                json!({
                    "class_type": trimmed,
                    "inputs": preprocessor_inputs(trimmed, &load_img_id, 0)
                }),
            );
            *next_id += 1;
            (preprocess_id, 0)
        } else {
            (load_img_id, 0)
        }
    } else {
        (load_img_id, 0)
    };

    let needs_mask = params
        .preset
        .as_deref()
        .is_some_and(|preset| preset == "inpainting")
        || params
            .controlnet_model
            .as_deref()
            .is_some_and(|name| name.to_lowercase().contains("inpainting"));

    let mask_source = if needs_mask {
        mask_image
            .filter(|image| !image.trim().is_empty())
            .map(|image| {
                let load_mask_id = next_id.to_string();
                workflow.insert(
                    load_mask_id.clone(),
                    json!({
                        "class_type": "LoadImageMask",
                        "inputs": {
                            "image": image,
                            "channel": "red"
                        }
                    }),
                );
                *next_id += 1;
                (load_mask_id, 0u32)
            })
    } else {
        None
    };

    let patch_loader_id = next_id.to_string();
    workflow.insert(
        patch_loader_id.clone(),
        json!({
            "class_type": "ModelPatchLoader",
            "inputs": {
                "name": params.controlnet_model.as_deref().unwrap_or("")
            }
        }),
    );
    *next_id += 1;

    let mut inputs = serde_json::Map::new();
    inputs.insert("model".into(), json!([model_source.0, model_source.1]));
    inputs.insert("model_patch".into(), json!([patch_loader_id, 0]));
    inputs.insert("image".into(), json!([image_source.0, image_source.1]));
    inputs.insert("strength".into(), json!(params.strength));
    inputs.insert("start_percent".into(), json!(params.start_percent));
    inputs.insert("end_percent".into(), json!(params.end_percent));
    if let Some((mask_node, mask_output)) = mask_source {
        inputs.insert("mask".into(), json!([mask_node, mask_output]));
    }

    let apply_id = next_id.to_string();
    workflow.insert(
        apply_id.clone(),
        json!({
            "class_type": "AnimaLLLiteApply",
            "inputs": inputs
        }),
    );
    *next_id += 1;

    result.model_source = (apply_id, 0);
    rewire_sampler_model(result);
}

fn current_sampler_model_source(result: &WorkflowResult) -> (String, u32) {
    result
        .workflow
        .get(&result.sampler_id)
        .and_then(|node| node.get("inputs"))
        .and_then(|inputs| inputs.get("model"))
        .and_then(|model| model.as_array())
        .and_then(|source| {
            let node_id = source.first()?.as_str()?.to_string();
            let output = source.get(1)?.as_u64()? as u32;
            Some((node_id, output))
        })
        .unwrap_or_else(|| result.model_source.clone())
}

fn rewire_sampler_model(result: &mut WorkflowResult) {
    if let Some(sampler_node) = result.workflow.get_mut(&result.sampler_id) {
        if let Some(inputs) = sampler_node.get_mut("inputs") {
            inputs["model"] = json!([result.model_source.0, result.model_source.1]);
        }
    }
}

fn preprocessor_inputs(
    preprocessor: &str,
    image_node: &str,
    image_output: u32,
) -> serde_json::Map<String, Value> {
    let mut inputs = serde_json::Map::new();
    inputs.insert("image".into(), json!([image_node, image_output]));
    inputs.insert("resolution".into(), json!(1024));

    match preprocessor {
        "OpenposePreprocessor" => {
            inputs.insert("detect_hand".into(), json!("enable"));
            inputs.insert("detect_body".into(), json!("enable"));
            inputs.insert("detect_face".into(), json!("enable"));
            inputs.insert("scale_stick_for_xinsr_cn".into(), json!("disable"));
        }
        "DWPreprocessor" => {
            inputs.insert("detect_hand".into(), json!("enable"));
            inputs.insert("detect_body".into(), json!("enable"));
            inputs.insert("detect_face".into(), json!("enable"));
            inputs.insert("bbox_detector".into(), json!("yolox_l.onnx"));
            inputs.insert("pose_estimator".into(), json!("dw-ll_ucoco_384.onnx"));
            inputs.insert("scale_stick_for_xinsr_cn".into(), json!("disable"));
        }
        "LineArtPreprocessor" => {
            inputs.insert("coarse".into(), json!("disable"));
        }
        "HEDPreprocessor" | "FakeScribblePreprocessor" => {
            inputs.insert("safe".into(), json!("enable"));
        }
        _ => {}
    }

    inputs
}

fn append_preprocessor_preview_save(
    workflow: &mut Map<String, Value>,
    next_id: &mut u32,
    image_source: &(String, u32),
) {
    let save_id = next_id.to_string();
    workflow.insert(
        save_id,
        json!({
            "class_type": "MooshieSaveImage",
            "inputs": {
                "images": [image_source.0.clone(), image_source.1],
                "bit_depth": "8bit",
                "output_format": "png",
                "output_role": "controlnet_preprocessor"
            }
        }),
    );
    *next_id += 1;
}

pub fn build_preprocessor_preview_workflow(image: &str, preprocessor: &str) -> Value {
    let mut workflow = Map::new();
    let mut next_id = 1u32;

    let load_img_id = next_id.to_string();
    workflow.insert(
        load_img_id.clone(),
        json!({
            "class_type": "LoadImage",
            "inputs": {
                "image": image
            }
        }),
    );
    next_id += 1;

    let image_source =
        if preprocessor.trim().is_empty() || preprocessor.trim().eq_ignore_ascii_case("none") {
            (load_img_id, 0)
        } else {
            let preprocess_id = next_id.to_string();
            workflow.insert(
                preprocess_id.clone(),
                json!({
                    "class_type": preprocessor,
                    "inputs": preprocessor_inputs(preprocessor, &load_img_id, 0)
                }),
            );
            next_id += 1;
            (preprocess_id, 0)
        };

    append_preprocessor_preview_save(&mut workflow, &mut next_id, &image_source);

    Value::Object(workflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_workflow_result() -> WorkflowResult {
        let mut workflow = Map::new();
        workflow.insert(
            "1".into(),
            json!({
                "class_type": "KSampler",
                "inputs": {
                    "model": ["base-model", 0]
                }
            }),
        );

        WorkflowResult {
            workflow,
            next_id: 2,
            image_output: ("image".into(), 0),
            model_source: ("base-model".into(), 0),
            clip_source: ("clip".into(), 0),
            positive_source: ("positive".into(), 0),
            negative_source: ("negative".into(), 0),
            vae_source: ("vae".into(), 0),
            sampler_id: "1".into(),
            refiner_model_source: None,
            base_sources: None,
        }
    }

    fn sample_controlnet() -> ControlNetParam {
        ControlNetParam {
            enabled: true,
            preset: None,
            controlnet_model: Some("anima-lllite-test.safetensors".into()),
            image: Some("control.png".into()),
            preprocessor: None,
            strength: 1.0,
            start_percent: 0.0,
            end_percent: 1.0,
        }
    }

    /// Guards the core `ModelPatchLoader` -> `AnimaLLLiteApply` shape. Emitting
    /// the third-party `lllite_name` / `preserve_wrapper` inputs instead fails
    /// validation on every ComfyUI >= 0.29 (#522).
    #[test]
    fn inject_anima_lllite_loads_model_patch_and_rewires_sampler() {
        let mut result = sample_workflow_result();

        inject_anima_lllite(&mut result, &sample_controlnet(), None);

        let apply_id = result.model_source.0.clone();
        let apply_node = result.workflow.get(&apply_id).unwrap();
        assert_eq!(
            apply_node.get("class_type").unwrap(),
            &json!("AnimaLLLiteApply")
        );
        let inputs = apply_node.get("inputs").unwrap();

        assert!(inputs.get("lllite_name").is_none());
        assert!(inputs.get("preserve_wrapper").is_none());

        let patch_source = inputs.get("model_patch").unwrap().as_array().unwrap();
        let patch_id = patch_source[0].as_str().unwrap();
        let patch_node = result.workflow.get(patch_id).unwrap();
        assert_eq!(
            patch_node.get("class_type").unwrap(),
            &json!("ModelPatchLoader")
        );
        assert_eq!(
            patch_node
                .get("inputs")
                .and_then(|i| i.get("name"))
                .unwrap(),
            &json!("anima-lllite-test.safetensors")
        );

        assert_eq!(
            result
                .workflow
                .get(&result.sampler_id)
                .and_then(|node| node.get("inputs"))
                .and_then(|inputs| inputs.get("model"))
                .unwrap(),
            &json!([apply_id, 0])
        );
    }

    #[test]
    fn inject_anima_lllite_wires_mask_for_inpainting_preset() {
        let mut result = sample_workflow_result();
        let mut params = sample_controlnet();
        params.preset = Some("inpainting".into());

        inject_anima_lllite(&mut result, &params, Some("mask.png"));

        let apply_node = result.workflow.get(&result.model_source.0).unwrap();
        let mask_source = apply_node
            .get("inputs")
            .and_then(|inputs| inputs.get("mask"))
            .and_then(|mask| mask.as_array())
            .expect("inpainting preset must wire a mask");
        let mask_id = mask_source[0].as_str().unwrap();
        assert_eq!(
            result
                .workflow
                .get(mask_id)
                .and_then(|node| node.get("class_type"))
                .unwrap(),
            &json!("LoadImageMask")
        );
    }

    #[test]
    fn active_controlnets_uses_controlnets_or_falls_back_to_legacy() {
        let mut p = GenerationParams::default();
        assert!(active_controlnets(&p).is_empty());

        let legacy = ControlNetParam {
            controlnet_model: Some("legacy.safetensors".into()),
            ..sample_controlnet()
        };
        p.controlnet = Some(legacy);
        let active = active_controlnets(&p);
        assert_eq!(active.len(), 1);
        assert_eq!(
            active[0].controlnet_model.as_deref(),
            Some("legacy.safetensors")
        );

        let slot0 = ControlNetParam {
            enabled: false,
            controlnet_model: Some("disabled.safetensors".into()),
            ..sample_controlnet()
        };
        let slot1 = ControlNetParam {
            enabled: true,
            controlnet_model: Some("depth.safetensors".into()),
            ..sample_controlnet()
        };
        p.controlnets = vec![slot0, slot1];
        let active = active_controlnets(&p);
        assert_eq!(active.len(), 1);
        assert_eq!(
            active[0].controlnet_model.as_deref(),
            Some("depth.safetensors")
        );

        // An explicit disabled controlnets list suppresses stale legacy `controlnet`.
        p.controlnets = vec![ControlNetParam {
            enabled: false,
            ..sample_controlnet()
        }];
        assert!(active_controlnets(&p).is_empty());
    }

    #[test]
    fn inject_anima_lllite_chains_multiple_patches_sequentially() {
        let mut result = sample_workflow_result();
        let cn1 = ControlNetParam {
            controlnet_model: Some("anima-lllite-depth.safetensors".into()),
            image: Some("depth.png".into()),
            ..sample_controlnet()
        };
        let cn2 = ControlNetParam {
            controlnet_model: Some("anima-lllite-canny.safetensors".into()),
            image: Some("canny.png".into()),
            ..sample_controlnet()
        };

        inject_anima_lllite(&mut result, &cn1, None);
        let first_apply = result.model_source.0.clone();
        inject_anima_lllite(&mut result, &cn2, None);
        let second_apply = result.model_source.0.clone();

        assert_ne!(first_apply, second_apply);
        let first_inputs = &result.workflow[&first_apply]["inputs"];
        let second_inputs = &result.workflow[&second_apply]["inputs"];
        assert_eq!(first_inputs["model"], json!(["base-model", 0]));
        assert_eq!(second_inputs["model"], json!([first_apply, 0]));
        assert_eq!(
            result.workflow[&result.sampler_id]["inputs"]["model"],
            json!([second_apply, 0])
        );
    }
}
