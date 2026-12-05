//! Read NovelAI's own image metadata back into the app's flat parameter map.
//!
//! Every PNG NovelAI returns already describes how it was made, in a format
//! nothing else uses: a set of named PNG text chunks (`Title`, `Description`,
//! `Software`, `Source`, `Comment`) rather than the single `parameters` chunk
//! A1111 and this app write. `Comment` holds the real payload as JSON.
//!
//! That is what makes copy-paste interop work in one direction. A user can copy
//! an image straight off novelai.net, press Ctrl+V in the app, and have the
//! prompt, seed and sampler land in the panel, because the image carries them.
//! The reverse direction needs no code at all: a pure NovelAI generation is
//! written to disk byte for byte (see `save_to_gallery_inner`), so copying it
//! back out hands NovelAI the exact file it produced, signature intact.
//!
//! Only genuine NovelAI images are read here: the entry points bail unless the
//! `Software` or `Source` chunk says so, and every other reader is tried first.
//!
//! # What is deliberately approximate
//!
//! - **The model.** `Source` names a version and a checksum ("NovelAI Diffusion
//!   V4.5 4BDE2A90"), not the API model id, and it does not distinguish Full
//!   from Curated. The version maps to the Full id, and the raw string is kept
//!   in `mooshie_novelai_source` so nothing is lost.
//! - **Quality tags and the UC preset.** NovelAI bakes both into the prompt and
//!   `uc` text before saving, so the captured prompt already contains them.
//!   Both toggles are therefore restored as off, or the app would append a
//!   second copy on the next generation.

use std::collections::HashMap;

use super::models::{EFFORT_HIGH, EFFORT_MEDIUM};
use super::presets::{QualityPreset, UcPreset};

/// The chunk NovelAI stamps its name into, and the value it writes.
const SOFTWARE_CHUNK: &str = "Software";
const SOFTWARE_VALUE: &str = "novelai";

/// Does this set of PNG text chunks come from NovelAI?
///
/// `Software` is the documented marker. `Source` is accepted as a fallback
/// because a few older exports carry the version string without `Software`.
pub fn is_novelai_chunks(chunks: &HashMap<String, String>) -> bool {
    let says_novelai = |key: &str| {
        chunks
            .get(key)
            .is_some_and(|v| v.to_ascii_lowercase().contains(SOFTWARE_VALUE))
    };
    says_novelai(SOFTWARE_CHUNK) || says_novelai("Source")
}

/// Parse NovelAI PNG text chunks into the app's flat metadata map.
///
/// Returns `None` for anything that is not a NovelAI image, so this can be
/// wired in as a fallback after every other reader has declined.
pub fn parse_chunks(chunks: &HashMap<String, String>) -> Option<HashMap<String, String>> {
    if !is_novelai_chunks(chunks) {
        return None;
    }

    let comment: serde_json::Value = chunks
        .get("Comment")
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(serde_json::Value::Null);
    let comment = comment.as_object();

    let mut params: HashMap<String, String> = HashMap::new();

    // Every image read through here came from NovelAI, whatever happens to the
    // fields below. This is the flag the frontend switches on, and the one a
    // re-imported post-processed image is stamped with on the way out.
    params.insert("mooshie_backend".into(), "novelai".into());

    // The V4 structured prompt block is authoritative when present: `prompt`
    // is a flattened rendering of it that folds the character prompts in.
    let positive = comment
        .and_then(|c| base_caption(c.get("v4_prompt")))
        .or_else(|| comment.and_then(|c| string_of(c.get("prompt")?)))
        .or_else(|| chunks.get("Description").cloned());
    if let Some(positive) = positive {
        params.insert("positive_prompt".into(), import_prompt(&positive));
    }

    let negative = comment
        .and_then(|c| base_caption(c.get("v4_negative_prompt")))
        .or_else(|| comment.and_then(|c| string_of(c.get("uc")?)));
    if let Some(negative) = negative {
        params.insert("negative_prompt".into(), import_prompt(&negative));
    }

    if let Some(comment) = comment {
        let direct: &[(&str, &str)] = &[
            ("steps", "steps"),
            ("scale", "cfg"),
            ("seed", "seed"),
            ("sampler", "sampler"),
            // NovelAI's noise schedule occupies the same slot as a local
            // scheduler: one dropdown, one value written per image.
            ("noise_schedule", "scheduler"),
        ];
        for &(nai_key, internal) in direct {
            if let Some(value) = comment.get(nai_key).and_then(string_of) {
                params.insert(internal.into(), value);
            }
        }

        if let (Some(w), Some(h)) = (
            comment.get("width").and_then(string_of),
            comment.get("height").and_then(string_of),
        ) {
            params.insert("size".into(), format!("{w}x{h}"));
        }

        let extras: &[(&str, &str)] = &[
            ("cfg_rescale", "mooshie_novelai_cfg_rescale"),
            (
                "dynamic_thresholding",
                "mooshie_novelai_dynamic_thresholding",
            ),
            // Which endpoint made the image. An `Img2ImgRequest` was seeded by
            // a source image nothing in the metadata carries, so the settings
            // here cannot reproduce it and the import dialog says so.
            ("request_type", "mooshie_novelai_request_type"),
        ];
        for &(nai_key, internal) in extras {
            if let Some(value) = comment.get(nai_key).and_then(string_of) {
                params.insert(internal.into(), value);
            }
        }

        // V5's recorded zero is a placeholder. Preserve real zero values from
        // older models and images with no known version. Mirrored in the TS reader.
        let is_v5 = chunks.get("Source").and_then(|s| model_id_from_source(s))
            == Some("nai-diffusion-5-full");
        if let Some(value) = comment.get("uncond_scale").and_then(string_of) {
            if value
                .parse::<f64>()
                .is_ok_and(|n| n.is_finite() && !(is_v5 && n == 0.0))
            {
                params.insert("mooshie_novelai_uncond_scale".into(), value);
            }
        }

        // Preserve inpainting strength for round-trip parity without touching
        // `add_original_image`: both novelai.net and MooshieUI send `false`
        // on the wire even when untouched pixels are preserved client-side.
        let is_infill = comment
            .get("request_type")
            .and_then(|v| v.as_str())
            .is_some_and(|rt| rt.to_ascii_lowercase().contains("infill"))
            || comment.contains_key("inpaintImg2ImgStrength");
        if is_infill {
            let strength = comment
                .get("img2img")
                .and_then(|v| v.get("strength"))
                .and_then(|v| v.as_f64())
                .or_else(|| {
                    comment
                        .get("inpaintImg2ImgStrength")
                        .and_then(|v| v.as_f64())
                });
            if let Some(s) = strength.filter(|s| s.is_finite() && *s > 0.0) {
                params.insert(
                    "mooshie_novelai_inpaint_strength".into(),
                    s.clamp(0.01, 1.0).to_string(),
                );
            }
        }

        // Variety+ is not stored as a boolean: NovelAI records the sigma it
        // starts skipping CFG above, and the feature is off when that is null.
        // Absent key leaves the panel's setting alone.
        if let Some(sigma) = comment.get("skip_cfg_above_sigma") {
            params.insert(
                "mooshie_novelai_variety_plus".into(),
                if sigma.is_null() { "false" } else { "true" }.into(),
            );
        }

        if let Some(use_coords) = comment
            .get("v4_prompt")
            .and_then(|v| v.get("use_coords"))
            .and_then(|v| v.as_bool())
        {
            params.insert("mooshie_novelai_use_coords".into(), use_coords.to_string());
        }

        if let Some(characters) = parse_characters(comment) {
            params.insert("mooshie_novelai_characters".into(), characters);
        }

        // NovelAI records both toggles as it ran them. The quality tags and
        // the preset text are folded into the captured prompt and UC as well;
        // the frontend import deals with that on the prompt side rather than
        // by forcing the panel's toggles off.
        //
        // Current images carry the client's `tag_hint_*` fields, numbered by
        // NovelAI's preset table rather than MooshieUI's, so they are mapped
        // back. Older images carry `qualityToggle`/`ucPreset`, where the
        // preset is an index into that model's own list: only 0 (Heavy) and
        // 1 (Light) mean the same thing on every model, so anything past them
        // leaves the panel alone rather than guess.
        match comment.get("tag_hint_qt").and_then(|v| v.as_u64()) {
            Some(0) => {
                params.insert("mooshie_novelai_quality_toggle".into(), "false".into());
            }
            Some(hint) => {
                if let Some(preset) = QualityPreset::from_tag_hint(hint) {
                    params.insert("mooshie_novelai_quality_toggle".into(), "true".into());
                    params.insert(
                        "mooshie_novelai_quality_preset".into(),
                        preset.index().to_string(),
                    );
                }
            }
            None => {
                if let Some(quality) = comment.get("qualityToggle").and_then(string_of) {
                    params.insert("mooshie_novelai_quality_toggle".into(), quality);
                }
            }
        }
        let preset = match comment.get("tag_hint_uc_preset").and_then(|v| v.as_u64()) {
            Some(hint) => UcPreset::from_tag_hint(hint),
            None => match comment.get("ucPreset").and_then(|v| v.as_u64()) {
                Some(0) => Some(UcPreset::Heavy),
                Some(1) => Some(UcPreset::Light),
                _ => None,
            },
        };
        if let Some(preset) = preset {
            params.insert(
                "mooshie_novelai_uc_preset".into(),
                preset.index().to_string(),
            );
        }
    }

    if let Some(source) = chunks.get("Source") {
        params.insert("mooshie_novelai_source".into(), source.clone());
        if let Some(model) = model_id_from_source(source) {
            params.insert("model".into(), model.into());
        }
        // Only V5 Full has an effort toggle, so only its images say which
        // side of it they came from.
        if is_medium_effort_source(source) {
            params.insert("mooshie_novelai_effort".into(), EFFORT_MEDIUM.into());
        } else if model_id_from_source(source) == Some("nai-diffusion-5-full") {
            params.insert("mooshie_novelai_effort".into(), EFFORT_HIGH.into());
        }
    }
    if let Some(generation_time) = chunks.get("Generation time") {
        params.insert(
            "mooshie_novelai_generation_time".into(),
            generation_time.clone(),
        );
    }

    Some(params)
}

/// Parse a NovelAI stealth-alpha payload.
///
/// NovelAI hides the same chunk set in the alpha LSBs as well as writing it in
/// the clear, so an image that lost its text chunks to a re-encode that kept
/// the pixels intact can still be read. The payload is a flat JSON object with
/// exactly the chunk names as keys, which is why it reuses [`parse_chunks`].
pub fn parse_stealth_json(text: &str) -> Option<HashMap<String, String>> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = root.as_object()?;
    let chunks: HashMap<String, String> = obj
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), string_of(value)?)))
        .collect();
    parse_chunks(&chunks)
}

/// The longest prompt read out of an image, in bytes.
///
/// Far past anything NovelAI accepts, whose prompts are capped in tokens. The
/// metadata comes from whatever image the user opened, and a small compressed
/// chunk can inflate to megabytes, so the text is cut before it lands in the
/// prompt panel.
const MAX_IMPORTED_PROMPT_BYTES: usize = 64 * 1024;

/// One imported prompt, capped in length and otherwise exactly as NovelAI
/// wrote it.
///
/// The weight syntax is deliberately not converted. `1.2::tag::`, `{tag}` and
/// `[tag]` are what the image was made with and what NovelAI reads, so they
/// are what the panel shows. A NovelAI request sends them as they stand, and a
/// local generation translates them when it is sent, the same as it does for a
/// prompt typed in that syntax.
fn import_prompt(text: &str) -> String {
    truncate_on_char_boundary(text, MAX_IMPORTED_PROMPT_BYTES).to_string()
}

/// The longest prefix of `text` that fits in `max` bytes without splitting a
/// character.
fn truncate_on_char_boundary(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    log::warn!(
        "NovelAI metadata: prompt of {} bytes cut to {end} on import",
        text.len()
    );
    &text[..end]
}

/// Pull `caption.base_caption` out of a V4 structured prompt block.
fn base_caption(block: Option<&serde_json::Value>) -> Option<String> {
    block?
        .get("caption")?
        .get("base_caption")?
        .as_str()
        .map(str::to_string)
}

/// Render a JSON scalar as the plain string the flat map holds.
///
/// Objects and arrays are refused rather than stringified: the flat map is
/// consumed as text by the frontend, and a stray `{...}` there would be applied
/// verbatim to a field that expects a number.
fn string_of(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Rebuild the app's character list from the V4 prompt blocks.
///
/// The positive and negative blocks are two parallel arrays in the same order,
/// so they are zipped back together by index. Emitted as JSON in the app's own
/// `NovelAiCharacter` shape so the frontend can apply it without a translation
/// step of its own.
fn parse_characters(comment: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let positives = char_captions(comment.get("v4_prompt"))?;
    let negatives = char_captions(comment.get("v4_negative_prompt")).unwrap_or_default();

    let characters: Vec<serde_json::Value> = positives
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let center = entry
                .get("centers")
                .and_then(|v| v.as_array())
                .and_then(|centers| centers.first())
                .cloned()
                .unwrap_or_else(|| serde_json::json!({ "x": 0.5, "y": 0.5 }));
            serde_json::json!({
                "prompt": import_prompt(
                    entry.get("char_caption").and_then(|v| v.as_str()).unwrap_or_default(),
                ),
                "negative_prompt": import_prompt(
                    negatives
                        .get(index)
                        .and_then(|n| n.get("char_caption"))
                        .and_then(|v| v.as_str())
                        .unwrap_or_default(),
                ),
                "center": center,
                "enabled": true,
            })
        })
        .collect();

    if characters.is_empty() {
        return None;
    }
    serde_json::to_string(&characters).ok()
}

/// Pull the per-character caption array out of a V4 structured prompt block.
fn char_captions(block: Option<&serde_json::Value>) -> Option<Vec<serde_json::Value>> {
    block?
        .get("caption")?
        .get("char_captions")?
        .as_array()
        .cloned()
}

/// Map NovelAI's `Source` string onto the API model id the app selects with.
///
/// `Source` carries a version and a weights checksum, not the model id, and
/// says nothing about Full versus Curated, so every version resolves to its
/// Full id. Longest version prefix wins, or "V4.5" would match the "V4" arm.
/// Weights checksums NovelAI's client reads as V5 Full on Medium effort.
/// `Source` names the distilled checkpoint only through these. Mirrored in
/// `novelaiPngMetadata.ts`.
const MEDIUM_EFFORT_SOURCE_HASHES: [&str; 2] = ["93F4BD30", "70AB5786"];

fn is_medium_effort_source(source: &str) -> bool {
    let upper = source.to_ascii_uppercase();
    upper.contains("V5")
        && MEDIUM_EFFORT_SOURCE_HASHES
            .iter()
            .any(|hash| upper.contains(hash))
}

fn model_id_from_source(source: &str) -> Option<&'static str> {
    let upper = source.to_ascii_uppercase();
    for (marker, model) in [
        ("V4.5", "nai-diffusion-4-5-full"),
        ("V5", "nai-diffusion-5-full"),
        ("V4", "nai-diffusion-4-full"),
    ] {
        if upper.contains(marker) {
            return Some(model);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medium_effort_is_read_off_the_source_checksum() {
        assert!(is_medium_effort_source("NovelAI Diffusion V5 93F4BD30"));
        assert!(is_medium_effort_source("NovelAI Diffusion V5 70AB5786"));
        assert!(!is_medium_effort_source("NovelAI Diffusion V5 657484A5"));
        assert!(!is_medium_effort_source("NovelAI Diffusion V4.5 4BDE2A90"));
    }

    #[test]
    fn only_v5_zero_uncond_scale_is_a_placeholder() {
        for source in [
            "NovelAI Diffusion V5 00000000",
            "NovelAI Diffusion V4 4F49EC75",
            "",
        ] {
            for value in ["0", "1", "0.5", "NaN", "Infinity", "invalid"] {
                let comment = serde_json::json!({"uncond_scale": value}).to_string();
                let metadata = parse_chunks(&chunks(&[
                    ("Software", "NovelAI"),
                    ("Source", source),
                    ("Comment", &comment),
                ]))
                .unwrap();
                let expected =
                    matches!(value, "0" | "1" | "0.5") && !(source.contains("V5") && value == "0");
                assert_eq!(
                    metadata.contains_key("mooshie_novelai_uncond_scale"),
                    expected,
                    "source={source}, value={value}"
                );
            }
        }
    }

    fn chunks(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn v4_comment() -> String {
        serde_json::json!({
            "prompt": "1girl, {blue hair}",
            "steps": 23,
            "height": 1216,
            "width": 832,
            "scale": 6.0,
            "uncond_scale": 1.0,
            "cfg_rescale": 0.4,
            "seed": 1234567890u64,
            "sampler": "k_euler_ancestral",
            "noise_schedule": "karras",
            "dynamic_thresholding": false,
            "qualityToggle": true,
            "ucPreset": 1,
            "skip_cfg_above_sigma": serde_json::Value::Null,
            "uc": "lowres, {bad anatomy}",
            "v4_prompt": {
                "caption": { "base_caption": "1girl, {blue hair}", "char_captions": [] },
                "use_coords": true,
                "use_order": true
            },
            "v4_negative_prompt": {
                "caption": { "base_caption": "lowres, {bad anatomy}", "char_captions": [] }
            }
        })
        .to_string()
    }

    #[test]
    fn a_non_novelai_chunk_set_is_declined() {
        let map = chunks(&[("parameters", "a photo"), ("Software", "AUTOMATIC1111")]);
        assert!(!is_novelai_chunks(&map));
        assert!(parse_chunks(&map).is_none());
    }

    #[test]
    fn the_source_chunk_alone_identifies_a_novelai_image() {
        let map = chunks(&[("Source", "NovelAI Diffusion V4.5 4BDE2A90")]);
        assert!(is_novelai_chunks(&map));
    }

    #[test]
    fn a_novelai_image_yields_the_generation_settings() {
        let comment = v4_comment();
        let map = chunks(&[
            ("Title", "AI generated image"),
            ("Software", "NovelAI"),
            ("Source", "NovelAI Diffusion V4.5 4BDE2A90"),
            ("Description", "1girl, {blue hair}"),
            ("Comment", &comment),
        ]);
        let params = parse_chunks(&map).expect("novelai chunks");

        assert_eq!(params.get("mooshie_backend").unwrap(), "novelai");
        assert_eq!(params.get("steps").unwrap(), "23");
        assert_eq!(params.get("cfg").unwrap(), "6.0");
        assert_eq!(params.get("seed").unwrap(), "1234567890");
        assert_eq!(params.get("sampler").unwrap(), "k_euler_ancestral");
        assert_eq!(params.get("scheduler").unwrap(), "karras");
        assert_eq!(params.get("size").unwrap(), "832x1216");
        assert_eq!(params.get("model").unwrap(), "nai-diffusion-4-5-full");
        assert_eq!(
            params.get("mooshie_novelai_source").unwrap(),
            "NovelAI Diffusion V4.5 4BDE2A90"
        );
        assert_eq!(params.get("mooshie_novelai_cfg_rescale").unwrap(), "0.4");
        assert_eq!(params.get("mooshie_novelai_use_coords").unwrap(), "true");
        // Variety+ was explicitly null, so it resets the panel flag to false.
        assert_eq!(params.get("mooshie_novelai_variety_plus").unwrap(), "false");
    }

    #[test]
    fn prompts_come_back_in_the_weight_syntax_novelai_wrote() {
        let comment = v4_comment();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert_eq!(params.get("positive_prompt").unwrap(), "1girl, {blue hair}");
        assert_eq!(
            params.get("negative_prompt").unwrap(),
            "lowres, {bad anatomy}"
        );
    }

    #[test]
    fn numeric_weights_are_imported_as_written() {
        let comment = serde_json::json!({
            "prompt": "1.2::rain, night::, -1::hat::, 1girl",
            "uc": "0.5::coat::",
        })
        .to_string();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert_eq!(
            params.get("positive_prompt").unwrap(),
            "1.2::rain, night::, -1::hat::, 1girl"
        );
        assert_eq!(params.get("negative_prompt").unwrap(), "0.5::coat::");
    }

    #[test]
    fn the_recorded_toggles_are_read_back_as_the_image_ran_them() {
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &v4_comment())]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert_eq!(
            params.get("mooshie_novelai_quality_toggle").unwrap(),
            "true"
        );
        assert_eq!(params.get("mooshie_novelai_uc_preset").unwrap(), "1");
    }

    #[test]
    fn current_images_are_read_through_the_tag_hints() {
        // As NovelAI's V5 sample images record them: Standard quality, Heavy
        // UC. The hint table is NovelAI's (2 = heavy), the stored value is
        // MooshieUI's (0 = Heavy).
        for (hint, stored) in [(2, "0"), (3, "1"), (4, "2"), (0, "3"), (5, "4")] {
            let comment = serde_json::json!({
                "prompt": "1girl",
                "tag_hint_qt": 1,
                "tag_hint_uc_preset": hint,
            })
            .to_string();
            let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
            let params = parse_chunks(&map).expect("novelai chunks");
            assert_eq!(params.get("mooshie_novelai_uc_preset").unwrap(), stored);
            assert_eq!(
                params.get("mooshie_novelai_quality_toggle").unwrap(),
                "true"
            );
            assert_eq!(params.get("mooshie_novelai_quality_preset").unwrap(), "0");
        }
    }

    #[test]
    fn light_quality_is_read_back_as_the_light_preset() {
        let comment = serde_json::json!({ "tag_hint_qt": 3 }).to_string();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert_eq!(
            params.get("mooshie_novelai_quality_toggle").unwrap(),
            "true"
        );
        assert_eq!(params.get("mooshie_novelai_quality_preset").unwrap(), "1");
    }

    #[test]
    fn presets_with_no_mooshie_slot_leave_the_panel_alone() {
        // 6 is a V1-era preset; a legacy index past Light differs per model.
        for comment in [
            serde_json::json!({ "tag_hint_uc_preset": 6, "tag_hint_qt": 0 }),
            serde_json::json!({ "ucPreset": 3 }),
        ] {
            let comment = comment.to_string();
            let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
            let params = parse_chunks(&map).expect("novelai chunks");
            assert!(
                !params.contains_key("mooshie_novelai_uc_preset"),
                "{comment}"
            );
        }
        let comment = serde_json::json!({ "tag_hint_qt": 0 }).to_string();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert_eq!(
            params.get("mooshie_novelai_quality_toggle").unwrap(),
            "false"
        );
        // Off says nothing about which stack was picked.
        assert!(!params.contains_key("mooshie_novelai_quality_preset"));
    }

    #[test]
    fn missing_toggles_leave_the_panel_alone() {
        let comment = serde_json::json!({ "prompt": "1girl" }).to_string();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert!(!params.contains_key("mooshie_novelai_quality_toggle"));
        assert!(!params.contains_key("mooshie_novelai_uc_preset"));
    }

    #[test]
    fn the_request_type_marks_an_image_that_cannot_be_reproduced() {
        let comment = serde_json::json!({ "request_type": "Img2ImgRequest" }).to_string();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert_eq!(
            params.get("mooshie_novelai_request_type").unwrap(),
            "Img2ImgRequest"
        );

        // A plain text-to-image generation still records the field, and the
        // dialog reads it as reproducible.
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &v4_comment())]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert!(!params.contains_key("mooshie_novelai_request_type"));
    }

    #[test]
    fn variety_plus_is_read_off_the_sigma_it_records() {
        let comment = serde_json::json!({ "skip_cfg_above_sigma": 19.34 }).to_string();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");
        assert_eq!(params.get("mooshie_novelai_variety_plus").unwrap(), "true");

        let null_comment =
            serde_json::json!({ "skip_cfg_above_sigma": serde_json::Value::Null }).to_string();
        let null_map = chunks(&[("Software", "NovelAI"), ("Comment", &null_comment)]);
        let null_params = parse_chunks(&null_map).expect("novelai chunks");
        assert_eq!(
            null_params.get("mooshie_novelai_variety_plus").unwrap(),
            "false"
        );

        let absent_comment = serde_json::json!({ "prompt": "1girl" }).to_string();
        let absent_map = chunks(&[("Software", "NovelAI"), ("Comment", &absent_comment)]);
        let absent_params = parse_chunks(&absent_map).expect("novelai chunks");
        assert!(!absent_params.contains_key("mooshie_novelai_variety_plus"));
    }

    #[test]
    fn character_prompts_are_zipped_back_into_the_app_shape() {
        let comment = serde_json::json!({
            "v4_prompt": {
                "caption": {
                    "base_caption": "2girls",
                    "char_captions": [
                        { "char_caption": "{red hair}", "centers": [{ "x": 0.25, "y": 0.5 }] },
                        { "char_caption": "blue hair", "centers": [{ "x": 0.75, "y": 0.5 }] }
                    ]
                }
            },
            "v4_negative_prompt": {
                "caption": {
                    "base_caption": "lowres",
                    "char_captions": [{ "char_caption": "hat", "centers": [] }]
                }
            }
        })
        .to_string();
        let map = chunks(&[("Software", "NovelAI"), ("Comment", &comment)]);
        let params = parse_chunks(&map).expect("novelai chunks");

        let raw = params
            .get("mooshie_novelai_characters")
            .expect("characters");
        let characters: serde_json::Value = serde_json::from_str(raw).unwrap();
        let characters = characters.as_array().unwrap();
        assert_eq!(characters.len(), 2);
        assert_eq!(characters[0]["prompt"], "{red hair}");
        assert_eq!(characters[0]["negative_prompt"], "hat");
        assert_eq!(characters[0]["center"]["x"], 0.25);
        assert_eq!(characters[0]["enabled"], true);
        // The second character has no matching negative, and gets an empty one
        // rather than dropping out of the list and shifting the coordinates.
        assert_eq!(characters[1]["prompt"], "blue hair");
        assert_eq!(characters[1]["negative_prompt"], "");
        assert_eq!(characters[1]["center"]["x"], 0.75);
    }

    #[test]
    fn the_stealth_payload_reads_the_same_as_the_chunks() {
        let payload = serde_json::json!({
            "Title": "AI generated image",
            "Software": "NovelAI",
            "Source": "NovelAI Diffusion V4 4F49EC75",
            "Description": "1girl",
            "Comment": v4_comment(),
        })
        .to_string();
        let params = parse_stealth_json(&payload).expect("novelai stealth payload");
        assert_eq!(params.get("model").unwrap(), "nai-diffusion-4-full");
        assert_eq!(params.get("steps").unwrap(), "23");
    }

    #[test]
    fn a_stealth_payload_from_another_tool_is_declined() {
        let payload =
            serde_json::json!({ "sui_image_params": { "prompt": "a photo" } }).to_string();
        assert!(parse_stealth_json(&payload).is_none());
    }

    #[test]
    fn the_version_in_source_picks_the_model_id() {
        assert_eq!(
            model_id_from_source("NovelAI Diffusion V4.5 4BDE2A90"),
            Some("nai-diffusion-4-5-full")
        );
        assert_eq!(
            model_id_from_source("NovelAI Diffusion V4 4F49EC75"),
            Some("nai-diffusion-4-full")
        );
        assert_eq!(
            model_id_from_source("NovelAI Diffusion V5 00000000"),
            Some("nai-diffusion-5-full")
        );
        // A V3 image predates every model the app offers, so the panel keeps
        // whatever checkpoint is already selected rather than being cleared.
        assert_eq!(model_id_from_source("Stable Diffusion F1022D28"), None);
    }

    #[test]
    fn native_infilling_reads_inpaint_strength_without_overwriting_add_original_image() {
        let comment_partial = serde_json::json!({
            "request_type": "NativeInfillingRequest",
            "add_original_image": false,
            "inpaintImg2ImgStrength": 0.65,
            "img2img": { "strength": 0.65, "color_correct": true }
        })
        .to_string();
        let params = parse_chunks(&chunks(&[
            ("Software", "NovelAI"),
            ("Comment", &comment_partial),
        ]))
        .expect("infill chunks");
        assert_eq!(
            params.get("mooshie_novelai_request_type").unwrap(),
            "NativeInfillingRequest"
        );
        assert_eq!(
            params.get("mooshie_novelai_inpaint_strength").unwrap(),
            "0.65"
        );
        assert!(!params.contains_key("mooshie_novelai_add_original_image"));

        let comment_top_only = serde_json::json!({
            "request_type": "NativeInfillingRequest",
            "add_original_image": false,
            "inpaintImg2ImgStrength": 0.8,
            "img2img": serde_json::Value::Null
        })
        .to_string();
        let top_params = parse_chunks(&chunks(&[
            ("Software", "NovelAI"),
            ("Comment", &comment_top_only),
        ]))
        .expect("infill chunks");
        assert_eq!(
            top_params.get("mooshie_novelai_inpaint_strength").unwrap(),
            "0.8"
        );
    }
}

#[cfg(test)]
mod prompt_cap_tests {
    use super::*;

    #[test]
    fn a_normal_prompt_is_imported_whole() {
        assert_eq!(import_prompt("1girl, {blue hair}"), "1girl, {blue hair}");
    }

    #[test]
    fn a_giant_prompt_is_cut_to_the_cap() {
        let giant = "{a}".repeat(1_000_000);
        let out = import_prompt(&giant);
        assert_eq!(out.len(), MAX_IMPORTED_PROMPT_BYTES);
        assert!(out.starts_with("{a}{a}"));
    }

    #[test]
    fn the_cut_never_splits_a_character() {
        // Three-byte characters, so the byte limit lands mid-character.
        let text = "\u{3053}".repeat(MAX_IMPORTED_PROMPT_BYTES);
        let cut = truncate_on_char_boundary(&text, MAX_IMPORTED_PROMPT_BYTES + 1);
        assert_eq!(cut.len(), MAX_IMPORTED_PROMPT_BYTES + 1 - 2);
        assert!(cut.chars().all(|c| c == '\u{3053}'));
        assert_eq!(truncate_on_char_boundary("short", 3), "sho");
        assert_eq!(truncate_on_char_boundary("short", 64), "short");
    }

    #[test]
    fn every_imported_prompt_field_is_capped() {
        let giant = "x".repeat(MAX_IMPORTED_PROMPT_BYTES * 4);
        let comment = serde_json::json!({
            "uc": giant,
            "v4_prompt": {
                "caption": {
                    "base_caption": giant,
                    "char_captions": [{ "char_caption": giant, "centers": [] }],
                },
            },
            "v4_negative_prompt": {
                "caption": { "char_captions": [{ "char_caption": giant }] },
            },
        })
        .to_string();
        let mut raw = HashMap::new();
        raw.insert("Software".to_string(), "NovelAI".to_string());
        raw.insert("Comment".to_string(), comment);
        let params = parse_chunks(&raw).expect("a NovelAI image");
        assert_eq!(params["positive_prompt"].len(), MAX_IMPORTED_PROMPT_BYTES);
        assert_eq!(params["negative_prompt"].len(), MAX_IMPORTED_PROMPT_BYTES);
        let characters: serde_json::Value =
            serde_json::from_str(&params["mooshie_novelai_characters"]).unwrap();
        for field in ["prompt", "negative_prompt"] {
            let text = characters[0][field].as_str().unwrap();
            assert_eq!(text.len(), MAX_IMPORTED_PROMPT_BYTES, "{field}");
        }
    }
}
