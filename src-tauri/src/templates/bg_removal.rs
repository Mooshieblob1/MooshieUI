use serde_json::{json, Value};

pub const DEFAULT_MODEL: &str = "birefnet.safetensors";
pub const DEFAULT_RESOLUTION: u32 = 1024;

pub const REQUIRED_NODES: &[&str] = &[
    "LoadImage",
    "LoadBackgroundRemovalModel",
    "RemoveBackground",
    "InvertMask",
    "JoinImageWithAlpha",
    "MooshieSaveImage",
];

/// Clamp and round background-removal inference resolution to ComfyUI's
/// `RemoveBackground` bounds (`256..=4096`, step `32`).
pub fn clamp_resolution(resolution: u32) -> u32 {
    let clamped = resolution.clamp(256, 4096);
    ((clamped + 16) / 32 * 32).clamp(256, 4096)
}

/// Build a ComfyUI v0.50.0 local background-removal workflow returning a
/// transparent RGBA PNG via `MooshieSaveImage`.
///
/// `RemoveBackground` outputs a foreground mask (`1.0` = foreground), while
/// ComfyUI's `JoinImageWithAlpha` node internally computes `1.0 - alpha`, so
/// `InvertMask` must sit between them to keep foreground opaque and
/// background transparent.
pub fn build(input_image: &str, model: &str, resolution: u32) -> Value {
    let model_name = match model.trim() {
        "" => DEFAULT_MODEL,
        trimmed => trimmed,
    };
    let res = clamp_resolution(resolution);

    json!({
        "1": {
            "class_type": "LoadImage",
            "inputs": {
                "image": input_image
            }
        },
        "2": {
            "class_type": "LoadBackgroundRemovalModel",
            "inputs": {
                "bg_removal_name": model_name
            }
        },
        "3": {
            "class_type": "RemoveBackground",
            "inputs": {
                "bg_removal_model": ["2", 0],
                "image": ["1", 0],
                "resolution": res
            }
        },
        "4": {
            "class_type": "InvertMask",
            "inputs": {
                "mask": ["3", 0]
            }
        },
        "5": {
            "class_type": "JoinImageWithAlpha",
            "inputs": {
                "image": ["1", 0],
                "alpha": ["4", 0]
            }
        },
        "6": {
            "class_type": "MooshieSaveImage",
            "inputs": {
                "images": ["5", 0]
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bg_removal_graph_inverts_mask_before_join_alpha() {
        let wf = build("input.png", "birefnet.safetensors", 1024);
        assert_eq!(wf["1"]["class_type"], "LoadImage");
        assert_eq!(wf["1"]["inputs"]["image"], "input.png");
        assert_eq!(wf["2"]["class_type"], "LoadBackgroundRemovalModel");
        assert_eq!(wf["2"]["inputs"]["bg_removal_name"], "birefnet.safetensors");
        assert_eq!(wf["3"]["class_type"], "RemoveBackground");
        assert_eq!(wf["3"]["inputs"]["bg_removal_model"], json!(["2", 0]));
        assert_eq!(wf["3"]["inputs"]["image"], json!(["1", 0]));
        assert_eq!(wf["3"]["inputs"]["resolution"], 1024);
        assert_eq!(wf["4"]["class_type"], "InvertMask");
        assert_eq!(wf["4"]["inputs"]["mask"], json!(["3", 0]));
        assert_eq!(wf["5"]["class_type"], "JoinImageWithAlpha");
        assert_eq!(wf["5"]["inputs"]["image"], json!(["1", 0]));
        assert_eq!(wf["5"]["inputs"]["alpha"], json!(["4", 0]));
        assert_eq!(wf["6"]["class_type"], "MooshieSaveImage");
        assert_eq!(wf["6"]["inputs"]["images"], json!(["5", 0]));
    }

    #[test]
    fn clamp_resolution_bounds_and_rounds_to_32() {
        for (input, expected) in [
            (0, 256),
            (128, 256),
            (256, 256),
            (1000, 992),
            (1024, 1024),
            (1040, 1056),
            (4095, 4096),
            (4096, 4096),
            (8192, 4096),
        ] {
            let out = clamp_resolution(input);
            assert_eq!(out, expected, "input {input}");
            assert!((256..=4096).contains(&out));
            assert_eq!(out % 32, 0);
        }
    }

    #[test]
    fn blank_model_defaults_to_birefnet() {
        let wf = build("photo.png", "   ", 1024);
        assert_eq!(wf["2"]["inputs"]["bg_removal_name"], DEFAULT_MODEL);
    }
}
