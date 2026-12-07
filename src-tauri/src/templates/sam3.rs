//! SAM3 click/text object segmentation workflow (`SAM3_Detect`).
//!
//! Uses ComfyUI v0.46.2+ core `SAM3_Detect` (`comfy_extras/nodes_sam3.py`)
//! with `CheckpointLoaderSimple` -> `LoadImage` -> optional `CLIPTextEncode`
//! -> `SAM3_Detect` -> `MaskToImage` -> `PreviewImage` (saves to `temp/` so the
//! user's `output/` directory stays clean).

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub const SAM3_DEFAULT_MODEL: &str = "sam3.1_multiplex_fp16.safetensors";
pub const SAM3_MODEL_URL: &str =
    "https://huggingface.co/Comfy-Org/sam3.1/resolve/main/checkpoints/sam3.1_multiplex_fp16.safetensors";
pub const SAM3_MODEL_CATEGORY: &str = "checkpoints";
pub const SAM3_MODEL_SIZE: &str = "~1.75 GB";
pub const SAM3_MODEL_SHA256: &str =
    "9ba99c92703c2e8b4f47de2d34a539bb8e18923049e238b780d70dbe6368eb03";

pub const SAM3_DETECT_NODE_ID: &str = "4";
pub const SAM3_OUTPUT_NODE_ID: &str = "6";

/// Pixel coordinate prompt for `SAM3_Detect` (`[{"x": int, "y": int}, ...]`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Sam3Point {
    pub x: i32,
    pub y: i32,
}

/// Build a ComfyUI API workflow that runs `SAM3_Detect` and previews the union
/// mask as an RGB PNG in ComfyUI's `temp/` directory.
pub fn build(
    image_name: &str,
    positive_points: &[Sam3Point],
    negative_points: &[Sam3Point],
    text_prompt: Option<&str>,
    threshold: f64,
    refine_iterations: i32,
    model_name: &str,
) -> Value {
    let mut workflow = Map::new();

    let resolved_model = {
        let trimmed = model_name.trim();
        if trimmed.is_empty() {
            SAM3_DEFAULT_MODEL
        } else {
            trimmed
        }
    };

    workflow.insert(
        "1".to_string(),
        json!({
            "class_type": "CheckpointLoaderSimple",
            "inputs": {
                "ckpt_name": resolved_model
            }
        }),
    );

    workflow.insert(
        "2".to_string(),
        json!({
            "class_type": "LoadImage",
            "inputs": {
                "image": image_name
            }
        }),
    );

    let clean_text = text_prompt.map(str::trim).filter(|s| !s.is_empty());
    if let Some(prompt) = clean_text {
        workflow.insert(
            "3".to_string(),
            json!({
                "class_type": "CLIPTextEncode",
                "inputs": {
                    "clip": ["1", 1],
                    "text": prompt
                }
            }),
        );
    }

    let safe_threshold = if threshold.is_finite() {
        threshold.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let safe_refine = refine_iterations.clamp(0, 5);

    let mut detect_inputs = Map::new();
    detect_inputs.insert("model".into(), json!(["1", 0]));
    detect_inputs.insert("image".into(), json!(["2", 0]));
    if clean_text.is_some() {
        detect_inputs.insert("conditioning".into(), json!(["3", 0]));
    }
    if !positive_points.is_empty() {
        let coords = serde_json::to_string(positive_points).unwrap_or_else(|_| "[]".to_string());
        detect_inputs.insert("positive_coords".into(), json!(coords));
    }
    if !negative_points.is_empty() {
        let coords = serde_json::to_string(negative_points).unwrap_or_else(|_| "[]".to_string());
        detect_inputs.insert("negative_coords".into(), json!(coords));
    }
    detect_inputs.insert("threshold".into(), json!(safe_threshold));
    detect_inputs.insert("refine_iterations".into(), json!(safe_refine));
    detect_inputs.insert("individual_masks".into(), json!(false));

    workflow.insert(
        SAM3_DETECT_NODE_ID.to_string(),
        json!({
            "class_type": "SAM3_Detect",
            "inputs": detect_inputs
        }),
    );

    workflow.insert(
        "5".to_string(),
        json!({
            "class_type": "MaskToImage",
            "inputs": {
                "mask": [SAM3_DETECT_NODE_ID, 0]
            }
        }),
    );

    workflow.insert(
        SAM3_OUTPUT_NODE_ID.to_string(),
        json!({
            "class_type": "PreviewImage",
            "inputs": {
                "images": ["5", 0]
            }
        }),
    );

    Value::Object(workflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_only_workflow_omits_text_conditioning() {
        let pos = vec![Sam3Point { x: 120, y: 240 }];
        let wf = build(
            "input_sam3.png",
            &pos,
            &[],
            Some("   "),
            0.5,
            2,
            SAM3_DEFAULT_MODEL,
        );

        assert!(wf.get("3").is_none());
        assert_eq!(wf["1"]["class_type"], "CheckpointLoaderSimple");
        assert_eq!(wf["1"]["inputs"]["ckpt_name"], SAM3_DEFAULT_MODEL);
        assert_eq!(wf["2"]["class_type"], "LoadImage");
        assert_eq!(wf["2"]["inputs"]["image"], "input_sam3.png");

        let detect = &wf[SAM3_DETECT_NODE_ID];
        assert_eq!(detect["class_type"], "SAM3_Detect");
        assert!(detect["inputs"].get("conditioning").is_none());
        assert!(detect["inputs"].get("negative_coords").is_none());
        assert_eq!(
            detect["inputs"]["positive_coords"],
            r#"[{"x":120,"y":240}]"#
        );
        assert_eq!(detect["inputs"]["threshold"], 0.5);
        assert_eq!(detect["inputs"]["refine_iterations"], 2);
        assert_eq!(detect["inputs"]["individual_masks"], false);

        assert_eq!(wf["5"]["class_type"], "MaskToImage");
        assert_eq!(wf["5"]["inputs"]["mask"], json!([SAM3_DETECT_NODE_ID, 0]));
        assert_eq!(wf[SAM3_OUTPUT_NODE_ID]["class_type"], "PreviewImage");
        assert_eq!(wf[SAM3_OUTPUT_NODE_ID]["inputs"]["images"], json!(["5", 0]));
    }

    #[test]
    fn text_only_workflow_wires_clip_text_encode() {
        let wf = build(
            "cat.png",
            &[],
            &[],
            Some("orange cat"),
            0.35,
            2,
            "custom_sam3.safetensors",
        );

        assert_eq!(wf["1"]["inputs"]["ckpt_name"], "custom_sam3.safetensors");
        assert_eq!(wf["3"]["class_type"], "CLIPTextEncode");
        assert_eq!(wf["3"]["inputs"]["clip"], json!(["1", 1]));
        assert_eq!(wf["3"]["inputs"]["text"], "orange cat");

        let detect = &wf[SAM3_DETECT_NODE_ID];
        assert_eq!(detect["inputs"]["conditioning"], json!(["3", 0]));
        assert!(detect["inputs"].get("positive_coords").is_none());
        assert!(detect["inputs"].get("negative_coords").is_none());
        assert_eq!(detect["inputs"]["threshold"], 0.35);
    }

    #[test]
    fn positive_and_negative_points_clamp_and_serialize() {
        let pos = vec![Sam3Point { x: 10, y: 20 }, Sam3Point { x: 50, y: 60 }];
        let neg = vec![Sam3Point { x: 300, y: 400 }];
        let wf = build("scene.png", &pos, &neg, None, 1.8, 9, "");

        assert!(wf.get("3").is_none());
        assert_eq!(wf["1"]["inputs"]["ckpt_name"], SAM3_DEFAULT_MODEL);
        let detect = &wf[SAM3_DETECT_NODE_ID];
        assert_eq!(
            detect["inputs"]["positive_coords"],
            r#"[{"x":10,"y":20},{"x":50,"y":60}]"#
        );
        assert_eq!(
            detect["inputs"]["negative_coords"],
            r#"[{"x":300,"y":400}]"#
        );
        assert_eq!(detect["inputs"]["threshold"], 1.0);
        assert_eq!(detect["inputs"]["refine_iterations"], 5);
    }
}
