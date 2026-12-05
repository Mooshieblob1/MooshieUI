//! Pure construction of the NovelAI `/ai/generate-image` request body.
//!
//! This module deliberately takes a lean [`PayloadInput`] rather than the full
//! `GenerationParams`, so every branch here is testable without building a
//! hundred-field struct. `mod.rs` owns the mapping from `GenerationParams`.

use serde_json::{json, Map, Value};

use super::models::{self, NovelAiModel};
use super::params::{NovelAiCharacter, NovelAiDirectorReference, NovelAiParams};
use super::presets::{self, QualityPreset, UcPreset};
use super::reference_canvas;

const REF_DESC_CHARACTER: &str = "character";
const REF_DESC_CHARACTER_MAIN_OUTFIT: &str = "character_mainoutfit";
const REF_DESC_OUTFIT: &str = "costume";
const REF_DESC_CHARACTER_STYLE: &str = "character&style";
const REF_DESC_CHARACTER_STYLE_ANY_OUTFIT: &str = "character&style_anyoutfit";

/// The generic half of a generation, extracted from `GenerationParams`.
#[derive(Debug, Clone, Default)]
pub struct PayloadInput {
    pub positive_prompt: String,
    pub negative_prompt: String,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub cfg: f64,
    pub seed: i64,
    pub sampler: String,
    /// Images per request. NovelAI bills each one.
    pub n_samples: u32,
    /// Base64 PNG for img2img and infill.
    pub input_image: Option<String>,
    /// Base64 PNG mask for infill.
    pub mask_image: Option<String>,
}

/// Build the full request body for a NovelAI image generation.
pub fn build(
    input: &PayloadInput,
    nai: &NovelAiParams,
    model: &NovelAiModel,
) -> Result<Value, String> {
    let action = normalise_action(&nai.action, input);
    let model = models::effective_for_action(model, &action);
    let has_active_refs = !active_director_references(nai, model, &action).is_empty();
    // Precise Reference requires High effort; ignore Medium when active references
    // apply so the user's stored effort setting does not need to be overwritten.
    let medium_effort = models::uses_medium_effort(model, &nai.effort) && !has_active_refs;
    let medium;
    let (input, nai) = if medium_effort {
        medium = with_medium_effort(input, nai);
        (&medium.0, &medium.1)
    } else {
        (input, nai)
    };
    // Own-line first, then auto-text, transparency and quality, so the `Text:`
    // block ends up last and on its own line: the API wants it at the very end
    // of the prompt, after every tag, and reads `, Text:` as a comma to render.
    // Running auto-text before quality lets `with_quality_tags` drop `no text`
    // for quoted lettering as well as a hand-written `Text:` block.
    // Transparency before quality is the order NovelAI's client writes them.
    let positive_prompt = text_block_on_own_line(&input.positive_prompt);
    let positive_prompt = without_artist_prefixes(&positive_prompt);
    let positive_prompt = with_text_blocks(&positive_prompt, model);
    let positive_prompt = with_transparency(&positive_prompt, nai, model);
    let quality = nai
        .quality_toggle
        .then(|| presets::quality_tags(model, QualityPreset::from_index(nai.quality_preset)))
        .flatten();
    let positive_prompt = with_quality_tags(&positive_prompt, quality.map(|(_, tags)| tags));
    let (uc_preset, negative_prompt) = with_uc_preset(
        &strip_artist_prefixes(&input.negative_prompt),
        &positive_prompt,
        nai,
        model,
    );
    let mut parameters = Map::new();

    parameters.insert("params_version".into(), json!(model.params_version));
    parameters.insert("width".into(), json!(input.width));
    parameters.insert("height".into(), json!(input.height));
    parameters.insert("scale".into(), json!(input.cfg));
    parameters.insert("sampler".into(), json!(input.sampler));
    parameters.insert("steps".into(), json!(input.steps));
    parameters.insert("n_samples".into(), json!(input.n_samples.clamp(1, 8)));
    parameters.insert("seed".into(), json!(input.seed));
    // Hints only: the text they name is already in the prompt and UC above.
    // NovelAI's client sends these in place of the old `ucPreset` and
    // `qualityToggle`, which the backend never expanded.
    // Both name the preset that applied, which on an older model can be the
    // fallback rather than the one picked.
    parameters.insert(
        "tag_hint_qt".into(),
        json!(quality.map_or(presets::QUALITY_HINT_NONE, |(preset, _)| preset.tag_hint())),
    );
    parameters.insert("tag_hint_uc_preset".into(), json!(uc_preset.tag_hint()));
    parameters.insert(
        "dynamic_thresholding".into(),
        json!(nai.dynamic_thresholding),
    );
    parameters.insert("cfg_rescale".into(), json!(nai.cfg_rescale));
    parameters.insert("noise_schedule".into(), json!(nai.noise_schedule));
    parameters.insert("uncond_scale".into(), json!(nai.uncond_scale));
    parameters.insert("controlnet_strength".into(), json!(1.0));
    parameters.insert("legacy".into(), json!(false));
    parameters.insert("legacy_v3_extend".into(), json!(false));
    parameters.insert("prefer_brownian".into(), json!(true));
    parameters.insert("deliberate_euler_ancestral_bug".into(), json!(false));
    parameters.insert("negative_prompt".into(), json!(negative_prompt));

    // "Variety+" disables CFG for the earliest, highest-noise steps. NovelAI
    // derives the cutoff from the pixel count rather than exposing a slider,
    // and omits it on V5.
    parameters.insert(
        "skip_cfg_above_sigma".into(),
        match (nai.variety_plus, model.variety_plus_sigma) {
            (true, Some(base)) => json!(variety_plus_sigma(base, input.width, input.height)),
            _ => Value::Null,
        },
    );

    // Capped at what the model seats (22 on V5, 6 before it): NovelAI's API
    // past the cap is untested, and a 400 there costs the user a paid request.
    let mut characters = nai.active_characters();
    characters.truncate(model.max_characters);
    let characters: Vec<NovelAiCharacter> = characters
        .into_iter()
        .map(|c| NovelAiCharacter {
            prompt: strip_artist_prefixes(&c.prompt),
            negative_prompt: strip_artist_prefixes(&c.negative_prompt),
            ..c.clone()
        })
        .collect();
    parameters.insert("use_coords".into(), json!(nai.use_coords));

    if model.v4_prompt {
        parameters.insert(
            "v4_prompt".into(),
            json!({
                "caption": {
                    "base_caption": positive_prompt,
                    "char_captions": characters
                        .iter()
                        .map(|c| json!({
                            "char_caption": c.prompt,
                            "centers": [{ "x": c.center.x, "y": c.center.y }],
                        }))
                        .collect::<Vec<_>>(),
                },
                "use_coords": nai.use_coords,
                "use_order": true,
                // Lives in BOTH prompt blocks, not just the negative one; the
                // V5 reference implementations added it here in their V5
                // commits.
                "legacy_uc": nai.legacy_uc,
            }),
        );
        parameters.insert(
            "v4_negative_prompt".into(),
            json!({
                "caption": {
                    "base_caption": negative_prompt,
                    "char_captions": characters
                        .iter()
                        .map(|c| json!({
                            "char_caption": c.negative_prompt,
                            "centers": [{ "x": c.center.x, "y": c.center.y }],
                        }))
                        .collect::<Vec<_>>(),
                },
                // Placement belongs to the positive block alone; the
                // references pin both flags false here rather than omitting
                // them.
                "use_coords": false,
                "use_order": false,
                "legacy_uc": nai.legacy_uc,
            }),
        );
        // The flat mirror of the same data. NovelAI's own client sends both.
        parameters.insert(
            "characterPrompts".into(),
            json!(characters
                .iter()
                .map(|c| json!({
                    "prompt": c.prompt,
                    "uc": c.negative_prompt,
                    "center": { "x": c.center.x, "y": c.center.y },
                    "enabled": true,
                }))
                .collect::<Vec<_>>()),
        );
    }

    let effective_effort = if medium_effort {
        models::EFFORT_MEDIUM
    } else {
        models::EFFORT_HIGH
    };
    let resolved_model = models::resolve_id(model, &action, effective_effort);
    if resolved_model.starts_with("nai-diffusion-5-") {
        parameters.insert("straight_alpha".into(), json!(true));
    }

    apply_vibes(&mut parameters, nai, model);
    apply_director_references(&mut parameters, nai, model, &action);
    apply_image_action(&mut parameters, input, nai, &action)?;

    Ok(json!({
        "input": positive_prompt,
        "model": resolved_model,
        "action": action,
        "parameters": Value::Object(parameters),
    }))
}

/// Pin what Medium effort fixes, the way NovelAI's client does before it
/// sends: 14 steps on Euler Ancestral, the Heavy UC preset with no custom UC
/// (base or per character), and no CFG rescale, which the medium checkpoint
/// does not support. NovelAI suggests negative emphasis in the prompt
/// (`-3::hat::`) in place of the UC.
fn with_medium_effort(input: &PayloadInput, nai: &NovelAiParams) -> (PayloadInput, NovelAiParams) {
    let input = PayloadInput {
        steps: models::MEDIUM_EFFORT_STEPS,
        sampler: models::MEDIUM_EFFORT_SAMPLER.to_string(),
        negative_prompt: String::new(),
        ..input.clone()
    };
    let mut nai = nai.clone();
    nai.uc_preset = UcPreset::Heavy.index();
    nai.cfg_rescale = 0.0;
    for character in &mut nai.characters {
        character.negative_prompt.clear();
    }
    (input, nai)
}

/// An action is only as good as the images backing it. A client that asks for
/// img2img without an image would otherwise burn Anlas on a 400.
fn normalise_action(action: &str, input: &PayloadInput) -> String {
    match action {
        "infill" if input.input_image.is_some() && input.mask_image.is_some() => "infill".into(),
        "img2img" | "infill" if input.input_image.is_some() => "img2img".into(),
        _ => "generate".into(),
    }
}

/// The tag NovelAI's own "Transparent BG" button inserts, at the weight their
/// release notes recommend for a clean cut-out.
const TRANSPARENCY_TAG: &str = "2.1::transparent background::";

/// Append the transparency tag when the toggle is on and the model can honour
/// it.
///
/// NovelAI ships transparency as a prompt tag rather than a request field, and
/// only the V5 VAE emits an alpha channel, so an older model would just spend
/// Anlas on a picture of a checkerboard. The tag is kept out of the user's
/// prompt box on purpose: the toggle owns it, so turning the toggle off takes
/// it away again cleanly.
fn with_transparency(prompt: &str, nai: &NovelAiParams, model: &NovelAiModel) -> String {
    if !nai.transparent_background || !model.alpha {
        return prompt.to_string();
    }
    // A user who typed the tag themselves already has what the toggle adds,
    // and a second copy would only fight the first one's weight.
    if prompt.to_lowercase().contains("transparent background") {
        return prompt.to_string();
    }
    append_before_text_block(prompt, TRANSPARENCY_TAG)
}

/// Append tags to the tag list, never the lettering: a user-written `Text:`
/// block must stay the last thing in the prompt, so the tags go in front of
/// it. A trailing comma on the tag list is folded into the join.
fn append_before_text_block(prompt: &str, tags: &str) -> String {
    let (head, text) = split_text_block(prompt);
    let trimmed = head.trim_end().trim_end_matches(',').trim_end();
    let joined = if trimmed.is_empty() {
        tags.to_string()
    } else {
        format!("{trimmed}, {tags}")
    };
    if text.is_empty() {
        joined
    } else {
        format!("{joined}\n{text}")
    }
}

/// Append the quality tags of the chosen preset, if any.
///
/// NovelAI's backend ignores the setting; its client writes the tags into the
/// prompt itself, as `prompt, very aesthetic, masterpiece, no text` for V5
/// Standard, and ahead of any `Text:` section. When a `Text:` lettering block
/// is present (hand-written or extracted from quotes), `no text` is omitted
/// from the stack so it does not fight the lettering. A prompt that already
/// carries the stack (one pasted back from a NovelAI image, say) is left as it
/// is rather than given a second copy.
fn with_quality_tags(prompt: &str, tags: Option<&str>) -> String {
    let Some(tags) = tags else {
        return prompt.to_string();
    };
    let (head, text) = split_text_block(prompt);
    let effective = if text.is_empty() {
        tags.to_string()
    } else {
        without_no_text(tags)
    };
    if effective.is_empty() || head.to_lowercase().contains(&effective) {
        return prompt.to_string();
    }
    append_before_text_block(prompt, &effective)
}

/// Remove `no text` from a comma-separated quality-tag stack, whether it sits
/// at the end (V4.5, V5) or the front (V4 Full).
fn without_no_text(tags: &str) -> String {
    tags.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("no text"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Prepend the undesired-content preset to the user's UC, the way NovelAI's
/// client does before sending (the backend does not expand the preset).
///
/// On a Full model the client also leads with `nsfw` whenever a preset is on
/// and the prompt does not ask for NSFW content; Curated is SFW already. The
/// preset that actually applied comes back too, because a model without the
/// chosen preset falls back to another and the tag hint has to name that one.
fn with_uc_preset(
    negative: &str,
    prompt: &str,
    nai: &NovelAiParams,
    model: &NovelAiModel,
) -> (UcPreset, String) {
    let (preset, prefix) = presets::uc_preset(model, UcPreset::from_index(nai.uc_preset));
    let Some(prefix) = prefix else {
        return (preset, negative.to_string());
    };
    let negative = negative.trim();
    // Same courtesy as the quality tags: a UC pasted back from a NovelAI image
    // already starts with the preset.
    let mut uc = if negative.contains(prefix) {
        negative.to_string()
    } else if negative.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}, {negative}")
    };
    if presets::guards_nsfw(model)
        && !prompt.to_lowercase().contains("nsfw")
        && !uc.to_lowercase().contains("nsfw")
    {
        uc = format!("nsfw, {uc}");
    }
    (preset, uc)
}

/// True when a line starts with `Text:` (case-insensitive, allowing leading
/// whitespace).
fn starts_with_text_label(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.len() >= 5 && trimmed.is_char_boundary(5) && trimmed[..5].eq_ignore_ascii_case("text:")
}

/// Split a prompt at the first `Text:` label that starts a line. The tail
/// begins at the label itself (leading blank lines are dropped); it is empty
/// when the prompt has no lettering block.
fn split_text_block(prompt: &str) -> (&str, &str) {
    let mut offset = 0;
    for line in prompt.split_inclusive('\n') {
        if starts_with_text_label(line) {
            let head = &prompt[..offset];
            let tail = prompt[offset..].trim_start();
            return (head, tail);
        }
        offset += line.len();
    }
    (prompt, "")
}

/// Move a `Text:` label that arrived comma-joined onto its own line.
///
/// NovelAI reads the prompt line by line and everything after `Text:` is
/// lettering, so `1girl, rain, Text: Mumei` renders a stray comma while
/// `1girl, rain\nText: Mumei` renders `Mumei`. Every frontend path is meant to
/// keep the newline, but this is the last stop before the payload, so the
/// label is put back on its own line here whenever it follows a comma on the
/// same line, and normalised to `Text:` casing. A `Text:` that is glued to a
/// word (`SubText:`) is left alone.
fn text_block_on_own_line(prompt: &str) -> String {
    let lower = prompt.to_ascii_lowercase();
    for (idx, _) in lower.match_indices("text:") {
        let head = &prompt[..idx];
        let boundary = head
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || c == ',');
        if !boundary {
            continue;
        }
        let after_label = &prompt[idx + 5..];
        let stripped = head.trim_end();
        // Already at the start of the prompt or of a line: canonicalise the
        // label casing to `Text:`.
        if stripped.is_empty() || head[stripped.len()..].contains('\n') {
            if &prompt[idx..idx + 5] == "Text:" {
                return prompt.to_string();
            }
            return format!("{head}Text:{after_label}");
        }
        if !stripped.ends_with(',') {
            return prompt.to_string();
        }
        let body = stripped.trim_end_matches(|c: char| c == ',' || c.is_whitespace());
        return format!("{body}\nText:{after_label}");
    }
    prompt.to_string()
}

/// Drop the `artist:` prefix people carry over from Danbooru's search box and
/// NovelAI's tag suggestion filter. Danbooru posts are tagged with the bare
/// name, so that is what the model was trained on; the prefix is dead weight
/// in the token budget and, inside a weight span, a little dilution. The
/// prefix is removed only at a tag boundary (start, after a comma, newline,
/// `::`, `{`, `[` or `(`), together with any spaces after the colon, so
/// `artist name`, `artist_name` and `subartist:` are untouched. The prompt box
/// keeps what the user typed; this runs on the outgoing payload only.
fn strip_artist_prefixes(prompt: &str) -> String {
    const PREFIX: &str = "artist:";
    let mut out = String::with_capacity(prompt.len());
    let mut rest = prompt;
    let mut prev: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        let at_boundary =
            prev.is_none_or(|p| p.is_whitespace() || matches!(p, ',' | ':' | '{' | '[' | '('));
        if at_boundary
            && rest.len() >= PREFIX.len()
            && rest.is_char_boundary(PREFIX.len())
            && rest[..PREFIX.len()].eq_ignore_ascii_case(PREFIX)
        {
            rest = rest[PREFIX.len()..].trim_start_matches([' ', '\t']);
            continue;
        }
        out.push(c);
        prev = Some(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// [`strip_artist_prefixes`] for the positive prompt: the `Text:` block is
/// lettering and is handed back byte for byte.
fn without_artist_prefixes(prompt: &str) -> String {
    let (head, text) = split_text_block(prompt);
    let head = strip_artist_prefixes(head);
    if text.is_empty() {
        head
    } else {
        format!("{head}{text}")
    }
}

/// Quote pairs that mark text to be rendered in the image. NovelAI's V5
/// announcement shows CJK corner brackets and typographic double quotes; the
/// straight ASCII quote is what most people type, so it pairs up too (first
/// one opens, the next one closes).
const TEXT_QUOTE_PAIRS: &[(char, char)] = &[('「', '」'), ('“', '”'), ('"', '"')];

/// Auto-format quoted prompt text into a trailing `Text:` block, the way
/// NovelAI's own V5 frontend does.
///
/// The quoted text stays where it was typed as well: NovelAI's docs recommend
/// repeating the text in natural language for reliability, and their client
/// keeps the quote in the prompt when it prepares the block. A `Text:` line the
/// user wrote themselves turns the transform off entirely, which is also
/// NovelAI's behaviour, so power users keep full control of the block.
fn with_text_blocks(prompt: &str, model: &NovelAiModel) -> String {
    if !model.auto_text {
        return prompt.to_string();
    }
    if prompt.lines().any(starts_with_text_label) {
        return prompt.to_string();
    }
    let pieces = extract_quoted(prompt);
    if pieces.is_empty() {
        return prompt.to_string();
    }
    // Multiple pieces are separated by an empty line, per NovelAI's text
    // rendering docs.
    format!("{}\nText: {}", prompt.trim_end(), pieces.join("\n\n"))
}

/// Every properly closed quote in the prompt, in order of appearance.
///
/// An unmatched quote is skipped rather than swallowing the rest of the
/// prompt, and an empty pair contributes nothing.
fn extract_quoted(prompt: &str) -> Vec<String> {
    let chars: Vec<char> = prompt.chars().collect();
    let mut pieces = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(&(_, close)) = TEXT_QUOTE_PAIRS.iter().find(|(open, _)| *open == chars[i]) {
            if let Some(j) = (i + 1..chars.len()).find(|&j| chars[j] == close) {
                let piece: String = chars[i + 1..j].iter().collect();
                let piece = piece.trim();
                if !piece.is_empty() {
                    pieces.push(piece.to_string());
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    pieces
}

/// NovelAI scales the Variety+ cutoff against the 832x1216 (104x152 latent)
/// reference area, so a larger canvas keeps CFG suppressed for longer.
fn variety_plus_sigma(base: f64, width: u32, height: u32) -> f64 {
    let w = (width.max(1) / 8) as f64;
    let h = (height.max(1) / 8) as f64;
    base * ((w * h) / (104.0 * 152.0)).sqrt()
}

fn apply_vibes(parameters: &mut Map<String, Value>, nai: &NovelAiParams, model: &NovelAiModel) {
    if !model.vibe_transfer || nai.vibes.is_empty() {
        return;
    }
    let mut refs = Vec::new();
    let mut strengths: Vec<f64> = Vec::new();
    for vibe in &nai.vibes {
        // Every vibe-capable model in the table is V4 or later, and those take
        // an encoded `.naiv4vibe` token here, never a raw image. `mod.rs` runs
        // the encode pass before this, so a vibe with no encoding is one that
        // failed to encode and is dropped rather than sent as a raw image,
        // which NovelAI answers with an opaque 500.
        let Some(encoding) = vibe.encoding.as_ref().filter(|s| !s.is_empty()) else {
            continue;
        };
        refs.push(json!(encoding));
        strengths.push(vibe.strength);
    }
    if refs.is_empty() {
        return;
    }
    if nai.normalize_reference_strength {
        normalize_strengths(&mut strengths);
    }
    parameters.insert("reference_image_multiple".into(), json!(refs));
    parameters.insert("reference_strength_multiple".into(), json!(strengths));
    // `information_extracted` is baked into the token at encode time, so V4
    // takes this flag in place of the per-image list V3 used. NovelAI's team
    // confirmed the backend ignores this key entirely, but their own client
    // sends it, so it is kept for request parity rather than for effect.
    parameters.insert(
        "normalize_reference_strength_multiple".into(),
        json!(nai.normalize_reference_strength),
    );
}

/// Scale the strengths so they sum to 1.
///
/// This is client-side work. `normalize_reference_strength_multiple` reaches
/// NovelAI untouched but the backend does nothing with it (confirmed by their
/// team); the official client divides the strengths itself before sending and
/// keeps the checkbox as local state. Doing it anywhere later would be wrong,
/// because the sliders are meant to keep showing the raw values the user set.
///
/// A sum of zero is left alone rather than divided by, and so is a set that
/// already sums to 1, which keeps two vibes at 0.5 a genuine no-op instead of
/// a round-trip through floating point.
fn normalize_strengths(strengths: &mut [f64]) {
    let total: f64 = strengths.iter().sum();
    if total <= 0.0 || (total - 1.0).abs() < f64::EPSILON {
        return;
    }
    for s in strengths.iter_mut() {
        *s /= total;
    }
}

fn active_director_references<'a>(
    nai: &'a NovelAiParams,
    model: &NovelAiModel,
    action: &str,
) -> Vec<&'a NovelAiDirectorReference> {
    if !model.precise_reference || (action == "infill" && !model.precise_reference_inpainting) {
        return Vec::new();
    }
    nai.director_references
        .iter()
        .filter(|r| {
            r.enabled
                && !r.image.is_empty()
                && (model.outfit_references || r.description != REF_DESC_OUTFIT)
        })
        .collect()
}

fn normalise_reference_description<'a>(description: &'a str, model: &NovelAiModel) -> &'a str {
    if model.outfit_references {
        return description;
    }
    match description {
        REF_DESC_CHARACTER_MAIN_OUTFIT => REF_DESC_CHARACTER,
        REF_DESC_CHARACTER_STYLE_ANY_OUTFIT => REF_DESC_CHARACTER_STYLE,
        _ => description,
    }
}

fn apply_director_references(
    parameters: &mut Map<String, Value>,
    nai: &NovelAiParams,
    model: &NovelAiModel,
    action: &str,
) {
    let active = active_director_references(nai, model, action);
    if active.is_empty() {
        return;
    }
    // NovelAI rejects a request carrying both systems, so the UI makes them
    // mutually exclusive and the payload enforces the same precedence.
    parameters.remove("reference_image_multiple");
    parameters.remove("reference_strength_multiple");
    parameters.remove("normalize_reference_strength_multiple");

    parameters.insert(
        "director_reference_images".into(),
        json!(active
            .iter()
            .map(|r| json!(reference_canvas::prepare_reference(
                strip_data_url(&r.image),
                model.precise_reference_canvas
            )))
            .collect::<Vec<_>>()),
    );
    parameters.insert(
        "director_reference_descriptions".into(),
        json!(active
            .iter()
            .map(|r| json!({
                "caption": {
                    "base_caption": normalise_reference_description(&r.description, model),
                    "char_captions": [],
                },
                "legacy_uc": false,
            }))
            .collect::<Vec<_>>()),
    );
    // Fixed at 1, matching NovelAI's own client. Unlike vibe transfer, where
    // this is the user-facing extraction slider, character reference has no
    // control for it: the second knob is Fidelity, below.
    parameters.insert(
        "director_reference_information_extracted".into(),
        json!(active.iter().map(|_| json!(1.0)).collect::<Vec<_>>()),
    );
    parameters.insert(
        "director_reference_strength_values".into(),
        json!(active.iter().map(|r| json!(r.strength)).collect::<Vec<_>>()),
    );
    // NovelAI sends Fidelity inverted, and rejects the request outright when
    // the array is missing. Models without Fidelity (V5) pin fidelity to 1.0
    // (secondary strength = 0.0).
    parameters.insert(
        "director_reference_secondary_strength_values".into(),
        json!(active
            .iter()
            .map(|r| json!(if model.precise_reference_fidelity {
                1.0 - r.fidelity
            } else {
                0.0
            }))
            .collect::<Vec<_>>()),
    );
}

fn apply_image_action(
    parameters: &mut Map<String, Value>,
    input: &PayloadInput,
    nai: &NovelAiParams,
    action: &str,
) -> Result<(), String> {
    if action == "generate" {
        return Ok(());
    }
    let image = input
        .input_image
        .as_ref()
        .ok_or("NovelAI img2img requires an input image")?;
    parameters.insert("image".into(), json!(strip_data_url(image)));
    parameters.insert("extra_noise_seed".into(), json!(input.seed));

    if action == "infill" {
        let mask = input
            .mask_image
            .as_ref()
            .ok_or("NovelAI infill requires a mask")?;
        let strength = if nai.inpaint_strength.is_finite() && nai.inpaint_strength > 0.0 {
            nai.inpaint_strength.clamp(0.01, 1.0)
        } else {
            1.0
        };
        parameters.insert("mask".into(), json!(strip_data_url(mask)));
        parameters.insert("inpaintImg2ImgStrength".into(), json!(strength));
        parameters.insert("noise".into(), json!(0.0));
        parameters.insert("add_original_image".into(), json!(nai.add_original_image));
        // NovelAI V4/V5 reads partial infill strength from `img2img` and omits
        // the object at full `1.0` strength.
        if (strength - 1.0).abs() > 1e-6 {
            parameters.insert(
                "img2img".into(),
                json!({
                    "strength": strength,
                    "color_correct": true,
                }),
            );
        }
    } else {
        parameters.insert("strength".into(), json!(nai.strength));
        parameters.insert("noise".into(), json!(nai.noise));
    }
    Ok(())
}

/// The frontend may send either a bare base64 blob or a full data URL.
///
/// `pub(super)` because the standalone upscaler takes the same field from the
/// same frontend and has to strip it the same way, without building a payload.
pub(super) fn strip_data_url(s: &str) -> &str {
    s.split_once("base64,").map_or(s, |(_, rest)| rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::novelai::params::{NovelAiCoord, NovelAiDirectorReference, NovelAiVibe};
    use base64::Engine as _;

    fn input() -> PayloadInput {
        PayloadInput {
            positive_prompt: "1girl, solo".into(),
            negative_prompt: "lowres".into(),
            width: 832,
            height: 1216,
            steps: 23,
            cfg: 7.0,
            seed: 42,
            sampler: "k_euler_ancestral".into(),
            n_samples: 1,
            ..Default::default()
        }
    }

    fn nai() -> NovelAiParams {
        NovelAiParams {
            model: "nai-diffusion-4-5-full".into(),
            action: "generate".into(),
            noise_schedule: "karras".into(),
            uncond_scale: 1.0,
            // Both off, so every other test sees the prompts it wrote. The
            // composition has its own tests below.
            quality_toggle: false,
            uc_preset: 3,
            add_original_image: true,
            strength: 0.7,
            inpaint_strength: 1.0,
            ..Default::default()
        }
    }

    fn v45() -> &'static NovelAiModel {
        models::find("nai-diffusion-4-5-full").unwrap()
    }

    #[test]
    fn builds_the_documented_top_level_shape() {
        let body = build(&input(), &nai(), v45()).unwrap();
        assert_eq!(body["input"], "1girl, solo");
        assert_eq!(body["model"], "nai-diffusion-4-5-full");
        assert_eq!(body["action"], "generate");
        let p = &body["parameters"];
        assert_eq!(p["steps"], 23);
        assert_eq!(p["scale"], 7.0);
        assert_eq!(p["sampler"], "k_euler_ancestral");
        assert_eq!(p["noise_schedule"], "karras");
        assert_eq!(p["seed"], 42);
        assert_eq!(p["n_samples"], 1);
    }

    #[test]
    fn params_version_follows_the_model() {
        // V5 endpoints declare params_version 4 in NovelAI's OpenAPI schema;
        // V4/V4.5 stay on 3.
        let v5 = models::find("nai-diffusion-5-full").unwrap();
        let body = build(&input(), &nai(), v5).unwrap();
        assert_eq!(body["parameters"]["params_version"], 4);

        let body = build(&input(), &nai(), v45()).unwrap();
        assert_eq!(body["parameters"]["params_version"], 3);
    }

    #[test]
    fn character_captions_carry_centres_and_negatives() {
        let mut n = nai();
        n.use_coords = true;
        n.characters = vec![
            NovelAiCharacter {
                prompt: "girl, red hair".into(),
                negative_prompt: "hat".into(),
                center: NovelAiCoord::from_grid(0, 2),
                enabled: true,
            },
            NovelAiCharacter {
                prompt: "boy".into(),
                negative_prompt: String::new(),
                center: NovelAiCoord::from_grid(4, 2),
                enabled: true,
            },
        ];
        let body = build(&input(), &n, v45()).unwrap();
        let caps = &body["parameters"]["v4_prompt"]["caption"]["char_captions"];
        assert_eq!(caps.as_array().unwrap().len(), 2);
        assert_eq!(caps[0]["char_caption"], "girl, red hair");
        assert_eq!(caps[0]["centers"][0]["x"], 0.1);
        assert_eq!(caps[0]["centers"][0]["y"], 0.5);
        assert_eq!(caps[1]["centers"][0]["x"], 0.9);

        let negs = &body["parameters"]["v4_negative_prompt"]["caption"]["char_captions"];
        assert_eq!(negs[0]["char_caption"], "hat");
        assert_eq!(body["parameters"]["use_coords"], true);
    }

    #[test]
    fn prompt_blocks_carry_the_reference_flag_set() {
        // Mirrors the V5 reference implementations (raspie10032, caru-ini):
        // `legacy_uc` lives inside BOTH prompt blocks, and the negative block
        // pins `use_coords`/`use_order` to false.
        let mut n = nai();
        n.use_coords = true;
        n.characters = vec![NovelAiCharacter {
            prompt: "girl".into(),
            center: NovelAiCoord { x: 0.1, y: 0.5 },
            enabled: true,
            ..Default::default()
        }];
        let v5 = models::find("nai-diffusion-5-full").unwrap();
        let body = build(&input(), &n, v5).unwrap();
        let pos = &body["parameters"]["v4_prompt"];
        assert_eq!(pos["use_coords"], true);
        assert_eq!(pos["use_order"], true);
        assert_eq!(pos["legacy_uc"], false);
        let neg = &body["parameters"]["v4_negative_prompt"];
        assert_eq!(neg["use_coords"], false);
        assert_eq!(neg["use_order"], false);
        assert_eq!(neg["legacy_uc"], false);
    }

    #[test]
    fn disabled_characters_never_reach_the_payload() {
        let mut n = nai();
        n.characters = vec![NovelAiCharacter {
            prompt: "ghost".into(),
            enabled: false,
            ..Default::default()
        }];
        let body = build(&input(), &n, v45()).unwrap();
        let caps = &body["parameters"]["v4_prompt"]["caption"]["char_captions"];
        assert!(caps.as_array().unwrap().is_empty());
    }

    #[test]
    fn vibes_are_dropped_on_models_that_lack_support() {
        let mut n = nai();
        n.vibes = vec![NovelAiVibe {
            encoding: Some("cached".into()),
            strength: 0.6,
            information_extracted: 1.0,
            ..Default::default()
        }];
        let v5 = models::find("nai-diffusion-5-full").unwrap();
        let body = build(&input(), &n, v5).unwrap();
        assert!(body["parameters"].get("reference_image_multiple").is_none());

        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(body["parameters"]["reference_image_multiple"][0], "cached");
        assert_eq!(body["parameters"]["reference_strength_multiple"][0], 0.6);
    }

    #[test]
    fn an_unencoded_vibe_is_dropped_rather_than_sent_raw() {
        // V4 answers a raw reference image with an opaque 500, so a vibe
        // whose encode pass did not run must not reach the wire at all.
        let mut n = nai();
        n.vibes = vec![
            NovelAiVibe {
                image: Some("rawpng".into()),
                strength: 0.5,
                ..Default::default()
            },
            NovelAiVibe {
                encoding: Some("token".into()),
                strength: 0.7,
                ..Default::default()
            },
        ];
        let body = build(&input(), &n, v45()).unwrap();
        let p = &body["parameters"];
        assert_eq!(p["reference_image_multiple"].as_array().unwrap().len(), 1);
        assert_eq!(p["reference_image_multiple"][0], "token");
        assert_eq!(p["reference_strength_multiple"][0], 0.7);
    }

    #[test]
    fn vibes_use_the_v4_key_set() {
        // `information_extracted` is baked into the token at encode time, so
        // V4 has no per-image list for it and takes a normalise flag instead.
        let mut n = nai();
        n.normalize_reference_strength = true;
        n.vibes = vec![NovelAiVibe {
            encoding: Some("token".into()),
            ..Default::default()
        }];
        let body = build(&input(), &n, v45()).unwrap();
        let p = &body["parameters"];
        assert_eq!(p["normalize_reference_strength_multiple"], true);
        assert!(p.get("reference_information_extracted_multiple").is_none());
    }

    #[test]
    fn normalize_scales_the_strengths_client_side() {
        // NovelAI's backend ignores the flag; the official client divides the
        // strengths itself. Two vibes at 1.0 have to leave here as 0.5 each.
        let mut n = nai();
        n.normalize_reference_strength = true;
        n.vibes = vec![
            NovelAiVibe {
                encoding: Some("a".into()),
                strength: 1.0,
                ..Default::default()
            },
            NovelAiVibe {
                encoding: Some("b".into()),
                strength: 1.0,
                ..Default::default()
            },
        ];
        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(
            body["parameters"]["reference_strength_multiple"],
            json!([0.5, 0.5])
        );
    }

    #[test]
    fn normalize_off_leaves_the_strengths_alone() {
        let mut n = nai();
        n.normalize_reference_strength = false;
        n.vibes = vec![
            NovelAiVibe {
                encoding: Some("a".into()),
                strength: 1.0,
                ..Default::default()
            },
            NovelAiVibe {
                encoding: Some("b".into()),
                strength: 1.0,
                ..Default::default()
            },
        ];
        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(
            body["parameters"]["reference_strength_multiple"],
            json!([1.0, 1.0])
        );
    }

    #[test]
    fn normalize_is_a_no_op_when_the_strengths_already_sum_to_one() {
        let mut n = nai();
        n.normalize_reference_strength = true;
        n.vibes = vec![
            NovelAiVibe {
                encoding: Some("a".into()),
                strength: 0.5,
                ..Default::default()
            },
            NovelAiVibe {
                encoding: Some("b".into()),
                strength: 0.5,
                ..Default::default()
            },
        ];
        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(
            body["parameters"]["reference_strength_multiple"],
            json!([0.5, 0.5])
        );
    }

    #[test]
    fn normalize_survives_an_all_zero_set() {
        // Dividing by the sum would produce NaN, which serialises to null and
        // would make NovelAI reject the whole request.
        let mut n = nai();
        n.normalize_reference_strength = true;
        n.vibes = vec![NovelAiVibe {
            encoding: Some("a".into()),
            strength: 0.0,
            ..Default::default()
        }];
        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(
            body["parameters"]["reference_strength_multiple"],
            json!([0.0])
        );
    }

    #[test]
    fn precise_reference_wins_over_vibes() {
        let mut n = nai();
        n.vibes = vec![NovelAiVibe {
            encoding: Some("cached".into()),
            ..Default::default()
        }];
        n.director_references = vec![NovelAiDirectorReference {
            image: "refpng".into(),
            description: "character&style".into(),
            strength: 0.8,
            fidelity: 1.0,
            enabled: true,
            ..Default::default()
        }];
        let body = build(&input(), &n, v45()).unwrap();
        let p = &body["parameters"];
        assert!(p.get("reference_image_multiple").is_none());
        // Not a decodable image, so it is passed through rather than dropped.
        assert_eq!(p["director_reference_images"][0], "refpng");
        assert_eq!(
            p["director_reference_descriptions"][0]["caption"]["base_caption"],
            "character&style"
        );
        assert_eq!(p["director_reference_strength_values"][0], 0.8);
    }

    #[test]
    fn a_reference_carries_the_arrays_novelai_requires() {
        let mut n = nai();
        n.director_references = vec![NovelAiDirectorReference {
            image: "refpng".into(),
            description: "character".into(),
            strength: 1.0,
            fidelity: 0.75,
            enabled: true,
            ..Default::default()
        }];
        let p = &build(&input(), &n, v45()).unwrap()["parameters"];
        // Missing this array is one of the two things #665 got wrong. Fidelity
        // reaches NovelAI inverted.
        assert_eq!(p["director_reference_secondary_strength_values"][0], 0.25);
        // Character reference has no extraction control; NovelAI's client pins
        // it to 1 and the request is rejected without the array.
        assert_eq!(p["director_reference_information_extracted"][0], 1.0);
        assert_eq!(
            p["director_reference_descriptions"][0]["legacy_uc"],
            json!(false)
        );
    }

    #[test]
    fn a_reference_image_is_letterboxed_onto_an_accepted_canvas() {
        use image::{DynamicImage, ImageFormat, RgbImage};
        use std::io::Cursor;

        // The shape the picker produces: longest side 1024, source ratio kept.
        // NovelAI's encoder answers anything but its three canvases with a 400.
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::new(1024, 683))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let engine = base64::engine::general_purpose::STANDARD;

        let mut n = nai();
        n.director_references = vec![NovelAiDirectorReference {
            image: engine.encode(png.into_inner()),
            ..Default::default()
        }];
        let p = &build(&input(), &n, v45()).unwrap()["parameters"];

        let sent = p["director_reference_images"][0].as_str().unwrap();
        let decoded = image::load_from_memory(&engine.decode(sent).unwrap()).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (1536, 1024));
    }

    #[test]
    fn img2img_without_an_image_degrades_to_generate() {
        let mut n = nai();
        n.action = "img2img".into();
        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(body["action"], "generate");
        assert!(body["parameters"].get("image").is_none());
    }

    #[test]
    fn img2img_carries_strength_and_extra_noise_seed() {
        let mut n = nai();
        n.action = "img2img".into();
        n.strength = 0.55;
        let mut i = input();
        i.input_image = Some("data:image/png;base64,AAAA".into());
        let body = build(&i, &n, v45()).unwrap();
        assert_eq!(body["action"], "img2img");
        assert_eq!(body["parameters"]["image"], "AAAA");
        assert_eq!(body["parameters"]["strength"], 0.55);
        assert_eq!(body["parameters"]["extra_noise_seed"], 42);
    }

    #[test]
    fn infill_swaps_the_model_and_sends_the_mask() {
        let mut n = nai();
        n.action = "infill".into();
        n.noise = 0.25;
        let mut i = input();
        i.input_image = Some("AAAA".into());
        i.mask_image = Some("BBBB".into());
        let body = build(&i, &n, v45()).unwrap();
        assert_eq!(body["action"], "infill");
        assert_eq!(body["model"], "nai-diffusion-4-5-full-inpainting");
        assert_eq!(body["parameters"]["mask"], "BBBB");
        assert_eq!(body["parameters"]["add_original_image"], true);
        assert_eq!(body["parameters"]["inpaintImg2ImgStrength"], 1.0);
        assert!(body["parameters"].get("strength").is_none());
        assert_eq!(body["parameters"]["noise"], 0.0);
        assert!(body["parameters"].get("img2img").is_none());
    }

    #[test]
    fn partial_infill_sends_img2img_with_color_correct() {
        let mut n = nai();
        n.action = "infill".into();
        n.inpaint_strength = 0.65;
        let mut i = input();
        i.input_image = Some("AAAA".into());
        i.mask_image = Some("BBBB".into());
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["parameters"]["inpaintImg2ImgStrength"], 0.65);
        assert!(body["parameters"].get("strength").is_none());
        assert_eq!(body["parameters"]["noise"], 0.0);
        assert_eq!(
            body["parameters"]["img2img"],
            json!({ "strength": 0.65, "color_correct": true })
        );
    }

    #[test]
    fn zero_default_inpaint_strength_falls_back_to_full_strength() {
        let mut n = nai();
        n.action = "infill".into();
        n.inpaint_strength = 0.0;
        let mut i = input();
        i.input_image = Some("AAAA".into());
        i.mask_image = Some("BBBB".into());
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["parameters"]["inpaintImg2ImgStrength"], 1.0);
        assert!(body["parameters"].get("strength").is_none());
        assert!(body["parameters"].get("img2img").is_none());
    }

    #[test]
    fn v5_sets_straight_alpha_except_when_infill_routes_to_v45() {
        let body = build(&input(), &nai(), v5()).unwrap();
        assert_eq!(body["parameters"]["straight_alpha"], true);

        let mut n = nai();
        n.action = "infill".into();
        let mut i = input();
        i.input_image = Some("AAAA".into());
        i.mask_image = Some("BBBB".into());

        let v5_infill = build(&i, &n, v5()).unwrap();
        assert_eq!(v5_infill["parameters"]["straight_alpha"], true);

        let v45_infill = build(&i, &n, v45()).unwrap();
        assert!(v45_infill["parameters"].get("straight_alpha").is_none());

        let v5_curated = models::find("nai-diffusion-5-curated").unwrap();
        let v5_curated_infill = build(&i, &n, v5_curated).unwrap();
        assert_eq!(
            v5_curated_infill["model"],
            "nai-diffusion-4-5-curated-inpainting"
        );
        assert!(v5_curated_infill["parameters"]
            .get("straight_alpha")
            .is_none());
    }

    #[test]
    fn infill_without_a_mask_falls_back_to_img2img() {
        let mut n = nai();
        n.action = "infill".into();
        let mut i = input();
        i.input_image = Some("AAAA".into());
        let body = build(&i, &n, v45()).unwrap();
        assert_eq!(body["action"], "img2img");
        assert_eq!(body["model"], "nai-diffusion-4-5-full");
    }

    #[test]
    fn variety_plus_sets_a_sigma_only_when_enabled_and_supported() {
        let body = build(&input(), &nai(), v45()).unwrap();
        assert!(body["parameters"]["skip_cfg_above_sigma"].is_null());

        let mut n = nai();
        n.variety_plus = true;
        let body = build(&input(), &n, v45()).unwrap();
        let sigma_v45 = body["parameters"]["skip_cfg_above_sigma"].as_f64().unwrap();
        assert!((sigma_v45 - 58.0).abs() < 1e-9);

        let v4 = models::find("nai-diffusion-4-full").unwrap();
        let body_v4 = build(&input(), &n, v4).unwrap();
        let sigma_v4 = body_v4["parameters"]["skip_cfg_above_sigma"]
            .as_f64()
            .unwrap();
        assert!((sigma_v4 - 19.0).abs() < 1e-9);

        let mut square = input();
        square.width = 1024;
        square.height = 1024;
        let body_sq = build(&square, &n, v45()).unwrap();
        let expected_sq = 58.0 * ((128.0_f64 * 128.0) / (104.0 * 152.0)).sqrt();
        assert!(
            (body_sq["parameters"]["skip_cfg_above_sigma"]
                .as_f64()
                .unwrap()
                - expected_sq)
                .abs()
                < 1e-9
        );

        let body_v5 = build(&input(), &n, v5()).unwrap();
        assert!(body_v5["parameters"]["skip_cfg_above_sigma"].is_null());
    }

    fn v5() -> &'static NovelAiModel {
        models::find("nai-diffusion-5-full").unwrap()
    }

    #[test]
    fn transparency_appends_the_tag_to_both_prompt_copies() {
        let mut n = nai();
        n.transparent_background = true;
        let body = build(&input(), &n, v5()).unwrap();
        let expected = "1girl, solo, 2.1::transparent background::";
        assert_eq!(body["input"], expected);
        assert_eq!(
            body["parameters"]["v4_prompt"]["caption"]["base_caption"],
            expected
        );
        // The negative prompt is left alone.
        assert_eq!(body["parameters"]["negative_prompt"], "lowres");
    }

    #[test]
    fn transparency_is_off_by_default() {
        let body = build(&input(), &nai(), v5()).unwrap();
        assert_eq!(body["input"], "1girl, solo");
    }

    #[test]
    fn transparency_is_ignored_by_models_without_an_alpha_channel() {
        // V4.5's VAE has no alpha channel, so the tag would only cost Anlas
        // for a picture of a checkerboard.
        let mut n = nai();
        n.transparent_background = true;
        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(body["input"], "1girl, solo");
    }

    #[test]
    fn transparency_does_not_double_up_a_tag_the_user_typed() {
        let mut n = nai();
        n.transparent_background = true;
        let mut i = input();
        i.positive_prompt = "1girl, Transparent Background".into();
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["input"], "1girl, Transparent Background");
    }

    #[test]
    fn transparency_tidies_the_join_and_survives_an_empty_prompt() {
        let mut n = nai();
        n.transparent_background = true;
        let mut i = input();
        i.positive_prompt = "1girl,  ".into();
        assert_eq!(
            build(&i, &n, v5()).unwrap()["input"],
            "1girl, 2.1::transparent background::"
        );

        i.positive_prompt = String::new();
        assert_eq!(
            build(&i, &n, v5()).unwrap()["input"],
            "2.1::transparent background::"
        );
    }

    #[test]
    fn quoted_text_appends_a_text_block_on_v5() {
        let mut i = input();
        i.positive_prompt = "1girl, sign saying \"hello world\"".into();
        let body = build(&i, &nai(), v5()).unwrap();
        let expected = "1girl, sign saying \"hello world\"\nText: hello world";
        assert_eq!(body["input"], expected);
        // The structured caption carries the same transformed prompt.
        assert_eq!(
            body["parameters"]["v4_prompt"]["caption"]["base_caption"],
            expected
        );
    }

    #[test]
    fn text_blocks_are_not_prepared_for_pre_v5_models() {
        let mut i = input();
        i.positive_prompt = "sign saying \"hello\"".into();
        let body = build(&i, &nai(), v45()).unwrap();
        assert_eq!(body["input"], "sign saying \"hello\"");
    }

    #[test]
    fn a_manual_text_block_disables_the_auto_formatting() {
        // Matching NovelAI's client: writing `Text:` yourself takes over.
        let mut i = input();
        i.positive_prompt = "sign saying \"hello\"\nText: HELLO".into();
        let body = build(&i, &nai(), v5()).unwrap();
        assert_eq!(body["input"], "sign saying \"hello\"\nText: HELLO");
    }

    #[test]
    fn multiple_quotes_are_separated_by_an_empty_line() {
        let mut i = input();
        i.positive_prompt = "poster \"BIG SALE\" and a tag saying \"50% off\"".into();
        let body = build(&i, &nai(), v5()).unwrap();
        assert_eq!(
            body["input"],
            "poster \"BIG SALE\" and a tag saying \"50% off\"\nText: BIG SALE\n\n50% off"
        );
    }

    #[test]
    fn cjk_and_typographic_quotes_are_matched_too() {
        let mut i = input();
        i.positive_prompt = "看板「こんにちは」, banner “Welcome”".into();
        let body = build(&i, &nai(), v5()).unwrap();
        assert_eq!(
            body["input"],
            "看板「こんにちは」, banner “Welcome”\nText: こんにちは\n\nWelcome"
        );
    }

    #[test]
    fn unmatched_and_empty_quotes_add_no_block() {
        // Straight quotes toggle-scan, so an empty pair contributes nothing
        // and a final quote with no partner is skipped, not left swallowing
        // the rest of the prompt.
        let mut i = input();
        i.positive_prompt = "empty \"\" pair, one lone \" quote".into();
        let body = build(&i, &nai(), v5()).unwrap();
        assert_eq!(body["input"], "empty \"\" pair, one lone \" quote");
    }

    #[test]
    fn text_block_lands_after_the_transparency_tag() {
        let mut n = nai();
        n.transparent_background = true;
        let mut i = input();
        i.positive_prompt = "sticker saying \"nya\"".into();
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(
            body["input"],
            "sticker saying \"nya\", 2.1::transparent background::\nText: nya"
        );
    }

    #[test]
    fn characters_are_truncated_to_the_model_cap() {
        let mut n = nai();
        n.characters = (0..8)
            .map(|idx| NovelAiCharacter {
                prompt: format!("char {idx}"),
                enabled: true,
                ..Default::default()
            })
            .collect();
        // V4.5 seats 6; the two extra slots must not reach the wire.
        let body = build(&input(), &n, v45()).unwrap();
        let caps = &body["parameters"]["v4_prompt"]["caption"]["char_captions"];
        assert_eq!(caps.as_array().unwrap().len(), 6);
        assert_eq!(
            body["parameters"]["characterPrompts"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
        // V5 seats 22, so all eight survive there.
        let body = build(&input(), &n, v5()).unwrap();
        let caps = &body["parameters"]["v4_prompt"]["caption"]["char_captions"];
        assert_eq!(caps.as_array().unwrap().len(), 8);
    }

    #[test]
    fn a_comma_joined_text_label_is_moved_onto_its_own_line() {
        assert_eq!(
            text_block_on_own_line("1girl, rain, Text: Mumei"),
            "1girl, rain\nText: Mumei"
        );
        // Trailing whitespace and repeated commas before the label go too.
        assert_eq!(
            text_block_on_own_line("1girl, rain,, Text:\nMumei\n\nHello"),
            "1girl, rain\nText:\nMumei\n\nHello"
        );
    }

    #[test]
    fn a_text_label_already_on_its_own_line_is_untouched() {
        for prompt in [
            "1girl, rain\nText: Mumei",
            "1girl, rain,\nText: Mumei",
            "1girl, rain,\n\nText:\nMumei",
            "Text: Mumei",
            // Glued to a word it is not a label, and without a comma it is left
            // to the user (a sentence can legitimately end in "Text:").
            "1girl, SubText: foo",
            "1girl rain Text: foo",
            "1girl, rain",
        ] {
            assert_eq!(text_block_on_own_line(prompt), prompt, "{prompt:?}");
        }
    }

    #[test]
    fn build_puts_a_comma_joined_text_label_on_its_own_line() {
        let mut i = input();
        i.positive_prompt = "1girl, rain, Text: Mumei".into();
        let body = build(&i, &nai(), v5()).unwrap();
        let expected = "1girl, rain\nText: Mumei";
        assert_eq!(body["input"], expected);
        assert_eq!(
            body["parameters"]["v4_prompt"]["caption"]["base_caption"],
            expected
        );
    }

    #[test]
    fn artist_prefixes_are_stripped_at_tag_boundaries() {
        for (prompt, want) in [
            ("artist:jtveemo, 1girl", "jtveemo, 1girl"),
            ("1girl, artist:jtveemo", "1girl, jtveemo"),
            ("1girl,\nArtist: k7", "1girl,\nk7"),
            ("1.2::artist:as109, artist:wlop::", "1.2::as109, wlop::"),
            (
                "{artist:foo}, [artist:bar], (artist:baz:1.1)",
                "{foo}, [bar], (baz:1.1)",
            ),
            ("artist:  spaced", "spaced"),
            ("ARTIST:caps", "caps"),
        ] {
            assert_eq!(strip_artist_prefixes(prompt), want, "{prompt:?}");
        }
    }

    #[test]
    fn artist_lookalikes_are_untouched() {
        for prompt in [
            "artist name, artist_name, artist self-insert",
            "subartist:foo, myartist:bar",
            "1girl, solo",
            "",
        ] {
            assert_eq!(strip_artist_prefixes(prompt), prompt, "{prompt:?}");
        }
    }

    #[test]
    fn artist_prefix_inside_the_text_block_is_lettering() {
        assert_eq!(
            without_artist_prefixes("artist:foo, 1girl,\n\nText:\nartist:foo\n\nHello"),
            "foo, 1girl,\n\nText:\nartist:foo\n\nHello"
        );
    }

    #[test]
    fn build_strips_artist_prefixes_from_every_prompt_field() {
        let mut n = nai();
        n.characters = vec![NovelAiCharacter {
            prompt: "1girl, artist:as109".into(),
            negative_prompt: "artist:wlop".into(),
            enabled: true,
            ..Default::default()
        }];
        let mut i = input();
        i.positive_prompt = "artist:jtveemo, 1girl, rain, Text: Mumei".into();
        i.negative_prompt = "artist:k7, lowres".into();
        let body = build(&i, &n, v5()).unwrap();
        let p = &body["parameters"];
        assert_eq!(body["input"], "jtveemo, 1girl, rain\nText: Mumei");
        assert_eq!(
            p["v4_prompt"]["caption"]["base_caption"],
            "jtveemo, 1girl, rain\nText: Mumei"
        );
        assert_eq!(p["negative_prompt"], "k7, lowres");
        assert_eq!(
            p["v4_negative_prompt"]["caption"]["base_caption"],
            "k7, lowres"
        );
        let ch = &p["v4_prompt"]["caption"]["char_captions"][0];
        assert_eq!(ch["char_caption"], "1girl, as109");
        let uc = &p["v4_negative_prompt"]["caption"]["char_captions"][0];
        assert_eq!(uc["char_caption"], "wlop");
        assert_eq!(p["characterPrompts"][0]["prompt"], "1girl, as109");
        assert_eq!(p["characterPrompts"][0]["uc"], "wlop");
    }

    fn presets_on(uc_preset: u8) -> NovelAiParams {
        NovelAiParams {
            quality_toggle: true,
            uc_preset,
            ..nai()
        }
    }

    const V5_HEAVY: &str = "lowres, artistic error, film grain, scan artifacts, worst quality, bad quality, jpeg artifacts, very displeasing, chromatic aberration, dithering, halftone, screentone, multiple views, logo, too many watermarks, negative space, blank page";

    #[test]
    fn v5_standard_quality_and_heavy_uc_match_the_official_client() {
        // The exact composition NovelAI's client sends for V5, Quality:
        // Standard + UC: Heavy, as recorded in its signed sample images.
        let mut i = input();
        i.negative_prompt = String::new();
        let body = build(&i, &presets_on(0), v5()).unwrap();
        let p = &body["parameters"];
        let prompt = "1girl, solo, very aesthetic, masterpiece, no text";
        assert_eq!(body["input"], prompt);
        assert_eq!(p["v4_prompt"]["caption"]["base_caption"], prompt);
        let uc = format!("nsfw, {V5_HEAVY}");
        assert_eq!(p["negative_prompt"], uc.as_str());
        assert_eq!(
            p["v4_negative_prompt"]["caption"]["base_caption"],
            uc.as_str()
        );
        assert_eq!(p["tag_hint_qt"], 1);
        assert_eq!(p["tag_hint_uc_preset"], 2);
        // The flags NovelAI's backend never expanded are gone.
        assert!(p.get("ucPreset").is_none());
        assert!(p.get("qualityToggle").is_none());
    }

    #[test]
    fn the_preset_leads_the_users_own_uc() {
        let body = build(&input(), &presets_on(0), v5()).unwrap();
        assert_eq!(
            body["parameters"]["negative_prompt"],
            format!("nsfw, {V5_HEAVY}, lowres")
        );
    }

    #[test]
    fn each_v5_preset_maps_to_its_text_and_tag_hint() {
        for (stored, hint, ends) in [
            (1, 3, "very displeasing, jpeg artifacts, 0::ai-generated::"),
            (2, 4, "@_@, mismatched pupils, glowing eyes, bad anatomy"),
            (4, 5, "multiple scenes, [[horror (theme)]], comic"),
        ] {
            let mut i = input();
            i.negative_prompt = String::new();
            let p = &build(&i, &presets_on(stored), v5()).unwrap()["parameters"];
            assert!(
                p["negative_prompt"].as_str().unwrap().ends_with(ends),
                "{stored}"
            );
            assert_eq!(p["tag_hint_uc_preset"], hint, "{stored}");
        }
    }

    #[test]
    fn furry_focus_leads_the_uc_on_v45_and_falls_back_to_heavy_on_v4() {
        let mut i = input();
        i.negative_prompt = String::new();
        let p = &build(&i, &presets_on(4), v45()).unwrap()["parameters"];
        assert!(p["negative_prompt"]
            .as_str()
            .unwrap()
            .starts_with("nsfw, {worst quality}, distracting watermark"));
        assert_eq!(p["tag_hint_uc_preset"], 5);

        let v4 = models::find("nai-diffusion-4-full").unwrap();
        let p = &build(&i, &presets_on(4), v4).unwrap()["parameters"];
        assert!(p["negative_prompt"]
            .as_str()
            .unwrap()
            .starts_with("nsfw, blurry, lowres, error, film grain"));
        assert_eq!(p["tag_hint_uc_preset"], 2);
    }

    #[test]
    fn light_quality_tags_on_v5() {
        let mut n = presets_on(3);
        n.quality_preset = 1;
        let body = build(&input(), &n, v5()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, solo, very aesthetic, amazing quality, no text"
        );
        assert_eq!(body["parameters"]["tag_hint_qt"], 3);
    }

    #[test]
    fn light_quality_falls_back_to_standard_before_v5() {
        let mut n = presets_on(3);
        n.quality_preset = 1;
        let body = build(&input(), &n, v45()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, solo, very aesthetic, masterpiece, no text"
        );
        // The hint names the stack that was actually written.
        assert_eq!(body["parameters"]["tag_hint_qt"], 1);
    }

    #[test]
    fn quality_off_ignores_the_preset() {
        let mut n = presets_on(3);
        n.quality_toggle = false;
        n.quality_preset = 1;
        let body = build(&input(), &n, v5()).unwrap();
        assert_eq!(body["input"], "1girl, solo");
        assert_eq!(body["parameters"]["tag_hint_qt"], 0);
    }

    #[test]
    fn none_and_quality_off_leave_the_prompts_alone() {
        let body = build(&input(), &nai(), v5()).unwrap();
        let p = &body["parameters"];
        assert_eq!(body["input"], "1girl, solo");
        assert_eq!(p["negative_prompt"], "lowres");
        assert_eq!(p["tag_hint_qt"], 0);
        assert_eq!(p["tag_hint_uc_preset"], 0);
    }

    #[test]
    fn curated_gets_the_preset_without_the_nsfw_guard() {
        let curated = models::find("nai-diffusion-5-curated").unwrap();
        let mut i = input();
        i.negative_prompt = String::new();
        let body = build(&i, &presets_on(0), curated).unwrap();
        assert_eq!(body["parameters"]["negative_prompt"], V5_HEAVY);
    }

    #[test]
    fn a_prompt_asking_for_nsfw_drops_the_guard() {
        let mut i = input();
        i.positive_prompt = "1girl, NSFW".into();
        i.negative_prompt = String::new();
        let body = build(&i, &presets_on(0), v5()).unwrap();
        assert_eq!(body["parameters"]["negative_prompt"], V5_HEAVY);
    }

    #[test]
    fn quality_tags_go_before_a_manual_text_block() {
        let mut i = input();
        i.positive_prompt = "1girl, rain,\nText:\nMumei\n\nHello".into();
        let body = build(&i, &presets_on(3), v5()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, rain, very aesthetic, masterpiece\nText:\nMumei\n\nHello"
        );
        assert_eq!(body["parameters"]["tag_hint_qt"], 1);
    }

    #[test]
    fn quality_tags_land_before_an_auto_text_block() {
        // Auto-text runs before quality tags so `no text` is dropped from the
        // stack and the lettering block stays last.
        let mut i = input();
        i.positive_prompt = "sign saying \"hello\"".into();
        let body = build(&i, &presets_on(3), v5()).unwrap();
        assert_eq!(
            body["input"],
            "sign saying \"hello\", very aesthetic, masterpiece\nText: hello"
        );
        assert_eq!(body["parameters"]["tag_hint_qt"], 1);
    }

    #[test]
    fn quality_tags_drop_no_text_across_presets_when_text_block_is_present() {
        let mut i = input();
        i.positive_prompt = "1girl, sign\nText: OPEN".into();

        // V5 Light drops trailing `no text`.
        let mut light = presets_on(3);
        light.quality_preset = 1;
        let body = build(&i, &light, v5()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, sign, very aesthetic, amazing quality\nText: OPEN"
        );
        assert_eq!(body["parameters"]["tag_hint_qt"], 3);

        // V4.5 Full drops trailing `no text`.
        let body = build(&i, &presets_on(3), v45()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, sign, very aesthetic, masterpiece\nText: OPEN"
        );
        assert_eq!(body["parameters"]["tag_hint_qt"], 1);

        // V4 Full drops leading `no text`.
        let v4 = models::find("nai-diffusion-4-full").unwrap();
        let body = build(&i, &presets_on(3), v4).unwrap();
        assert_eq!(
            body["input"],
            "1girl, sign, best quality, very aesthetic, absurdres\nText: OPEN"
        );
        assert_eq!(body["parameters"]["tag_hint_qt"], 1);
    }

    #[test]
    fn lowercase_text_label_is_recognised_and_canonicalised() {
        let mut i = input();
        i.positive_prompt = "1girl, rain, text: Mumei".into();
        let body = build(&i, &presets_on(3), v5()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, rain, very aesthetic, masterpiece\nText: Mumei"
        );

        i.positive_prompt = "1girl, rain\nTEXT: Mumei".into();
        let body = build(&i, &presets_on(3), v5()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, rain, very aesthetic, masterpiece\nText: Mumei"
        );

        // Lowercase manual `text:` still disables duplicate auto-text
        // extraction for quoted phrases.
        i.positive_prompt = "sign saying \"hello\"\ntext: HELLO".into();
        let body = build(&i, &presets_on(3), v5()).unwrap();
        assert_eq!(
            body["input"],
            "sign saying \"hello\", very aesthetic, masterpiece\nText: HELLO"
        );
    }

    #[test]
    fn quality_tags_follow_the_transparency_tag() {
        let mut n = presets_on(3);
        n.transparent_background = true;
        let body = build(&input(), &n, v5()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, solo, 2.1::transparent background::, very aesthetic, masterpiece, no text"
        );
    }

    #[test]
    fn quality_tags_survive_an_empty_prompt_and_are_not_doubled() {
        let mut i = input();
        i.positive_prompt = String::new();
        assert_eq!(
            build(&i, &presets_on(3), v5()).unwrap()["input"],
            "very aesthetic, masterpiece, no text"
        );

        i.positive_prompt = "1girl, very aesthetic, masterpiece, no text".into();
        assert_eq!(
            build(&i, &presets_on(3), v5()).unwrap()["input"],
            "1girl, very aesthetic, masterpiece, no text"
        );
    }

    #[test]
    fn a_uc_already_carrying_the_preset_is_not_doubled() {
        let mut i = input();
        i.negative_prompt = format!("nsfw, {V5_HEAVY}, hat");
        let body = build(&i, &presets_on(0), v5()).unwrap();
        assert_eq!(
            body["parameters"]["negative_prompt"],
            format!("nsfw, {V5_HEAVY}, hat")
        );
    }

    #[test]
    fn older_models_get_their_own_text() {
        let v4 = models::find("nai-diffusion-4-full").unwrap();
        let mut i = input();
        i.negative_prompt = String::new();
        // V4 Full has no Human Focus preset; the client falls back to Heavy,
        // and the tag hint names the preset that applied.
        let body = build(&i, &presets_on(2), v4).unwrap();
        let p = &body["parameters"];
        assert_eq!(
            body["input"],
            "1girl, solo, no text, best quality, very aesthetic, absurdres"
        );
        assert!(p["negative_prompt"]
            .as_str()
            .unwrap()
            .starts_with("nsfw, blurry, lowres, error, film grain"));
        assert_eq!(p["tag_hint_uc_preset"], 2);

        let body = build(&i, &presets_on(1), v45()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, solo, very aesthetic, masterpiece, no text"
        );
        assert_eq!(
            body["parameters"]["negative_prompt"],
            "nsfw, lowres, artistic error, scan artifacts, worst quality, bad quality, jpeg artifacts, multiple views, very displeasing, too many watermarks, negative space, blank page"
        );
    }

    #[test]
    fn character_negatives_do_not_get_the_preset() {
        let mut n = presets_on(0);
        n.characters = vec![NovelAiCharacter {
            prompt: "girl".into(),
            negative_prompt: "hat".into(),
            enabled: true,
            ..Default::default()
        }];
        let p = &build(&input(), &n, v5()).unwrap()["parameters"];
        assert_eq!(
            p["v4_negative_prompt"]["caption"]["char_captions"][0]["char_caption"],
            "hat"
        );
        assert_eq!(p["characterPrompts"][0]["uc"], "hat");
    }

    #[test]
    fn transparency_goes_in_front_of_a_manual_text_block() {
        let mut n = nai();
        n.transparent_background = true;
        let mut i = input();
        i.positive_prompt = "1girl, rain,\nText:\nMumei\n\nHello".into();
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(
            body["input"],
            "1girl, rain, 2.1::transparent background::\nText:\nMumei\n\nHello"
        );
    }

    fn medium(n: NovelAiParams) -> NovelAiParams {
        NovelAiParams {
            effort: models::EFFORT_MEDIUM.into(),
            ..n
        }
    }

    #[test]
    fn medium_effort_pins_what_novelais_client_fixes() {
        let mut n = medium(presets_on(1));
        n.sampler = "k_dpmpp_2m".into();
        n.cfg_rescale = 0.4;
        n.characters = vec![NovelAiCharacter {
            prompt: "girl".into(),
            negative_prompt: "hat".into(),
            center: NovelAiCoord::from_grid(2, 2),
            enabled: true,
        }];
        let mut i = input();
        i.sampler = "k_dpmpp_2m".into();
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-5-full-medium");
        let p = &body["parameters"];
        assert_eq!(p["steps"], 14);
        assert_eq!(p["sampler"], "k_euler_ancestral");
        assert_eq!(p["cfg_rescale"], 0.0);
        // Heavy and nothing else: the user's UC ("lowres") and the
        // character's are dropped, and the Light pick is overridden.
        let uc = format!("nsfw, {V5_HEAVY}");
        assert_eq!(p["negative_prompt"], uc.as_str());
        assert_eq!(p["tag_hint_uc_preset"], 2);
        assert_eq!(p["characterPrompts"][0]["uc"], "");
        assert_eq!(
            p["v4_negative_prompt"]["caption"]["char_captions"][0]["char_caption"],
            ""
        );
        // Guidance stays the user's.
        assert_eq!(p["scale"], 7.0);
    }

    #[test]
    fn medium_effort_infill_uses_the_medium_inpainting_checkpoint() {
        let mut n = medium(nai());
        n.action = "infill".into();
        let mut i = input();
        i.input_image = Some("aW1n".into());
        i.mask_image = Some("bWFzaw==".into());
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-5-full-medium-inpainting");
        assert_eq!(body["action"], "infill");
    }

    #[test]
    fn medium_effort_is_ignored_on_a_model_without_it() {
        let body = build(&input(), &medium(nai()), v45()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-4-5-full");
        assert_eq!(body["parameters"]["steps"], 23);
        assert_eq!(body["parameters"]["negative_prompt"], "lowres");
    }

    #[test]
    fn high_effort_leaves_v5_full_as_it_was() {
        let n = NovelAiParams {
            effort: models::EFFORT_HIGH.into(),
            ..nai()
        };
        let body = build(&input(), &n, v5()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-5-full");
        assert_eq!(body["parameters"]["steps"], 23);
    }

    #[test]
    fn v5_precise_reference_supports_outfits_strength_5_buckets_and_pins_fidelity() {
        use image::{DynamicImage, ImageFormat, RgbImage};
        use std::io::Cursor;

        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::new(1024, 683))
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        let engine = base64::engine::general_purpose::STANDARD;
        let encoded = engine.encode(png.into_inner());

        for model_id in ["nai-diffusion-5-full", "nai-diffusion-5-curated"] {
            let model = models::find(model_id).unwrap();
            let mut n = nai();
            n.director_references = vec![
                NovelAiDirectorReference {
                    image: encoded.clone(),
                    description: REF_DESC_OUTFIT.into(),
                    strength: 2.5,
                    fidelity: 0.25,
                    enabled: true,
                    ..Default::default()
                },
                NovelAiDirectorReference {
                    image: "refpng".into(),
                    description: REF_DESC_CHARACTER_MAIN_OUTFIT.into(),
                    strength: 1.5,
                    fidelity: 0.4,
                    enabled: true,
                    ..Default::default()
                },
                NovelAiDirectorReference {
                    image: "refpng".into(),
                    description: REF_DESC_CHARACTER_STYLE_ANY_OUTFIT.into(),
                    strength: 3.0,
                    fidelity: 0.0,
                    enabled: true,
                    ..Default::default()
                },
            ];
            let p = &build(&input(), &n, model).unwrap()["parameters"];
            let sent = p["director_reference_images"][0].as_str().unwrap();
            let decoded = image::load_from_memory(&engine.decode(sent).unwrap()).unwrap();
            assert_eq!(
                (decoded.width(), decoded.height()),
                reference_canvas::choose_v5_bucket(1024, 683),
                "{model_id}"
            );
            assert_eq!(
                p["director_reference_descriptions"][0]["caption"]["base_caption"],
                "costume"
            );
            assert_eq!(
                p["director_reference_descriptions"][1]["caption"]["base_caption"],
                "character_mainoutfit"
            );
            assert_eq!(
                p["director_reference_descriptions"][2]["caption"]["base_caption"],
                "character&style_anyoutfit"
            );
            assert_eq!(
                p["director_reference_strength_values"],
                json!([2.5, 1.5, 3.0])
            );
            assert_eq!(
                p["director_reference_secondary_strength_values"],
                json!([0.0, 0.0, 0.0])
            );
        }
    }

    #[test]
    fn v5_infill_omits_precise_references() {
        let mut n = nai();
        n.action = "infill".into();
        n.director_references = vec![NovelAiDirectorReference {
            image: "refpng".into(),
            description: REF_DESC_CHARACTER.into(),
            strength: 1.0,
            fidelity: 1.0,
            enabled: true,
            ..Default::default()
        }];
        let mut i = input();
        i.input_image = Some("AAAA".into());
        i.mask_image = Some("BBBB".into());
        let body = build(&i, &n, v5()).unwrap();
        let p = &body["parameters"];
        assert!(p.get("director_reference_images").is_none());
        assert!(p.get("director_reference_descriptions").is_none());
        assert!(p.get("director_reference_strength_values").is_none());
        assert!(p
            .get("director_reference_secondary_strength_values")
            .is_none());
    }

    #[test]
    fn v5_medium_effort_forces_high_while_precise_reference_is_active() {
        let mut n = medium(presets_on(1));
        n.sampler = "k_dpmpp_2m".into();
        n.cfg_rescale = 0.4;
        n.characters = vec![NovelAiCharacter {
            prompt: "girl".into(),
            negative_prompt: "hat".into(),
            center: NovelAiCoord::from_grid(2, 2),
            enabled: true,
        }];
        n.director_references = vec![NovelAiDirectorReference {
            image: "refpng".into(),
            description: REF_DESC_OUTFIT.into(),
            strength: 1.2,
            fidelity: 0.5,
            enabled: true,
            ..Default::default()
        }];
        let mut i = input();
        i.sampler = "k_dpmpp_2m".into();

        // txt2img forces High effort and keeps user steps/sampler/UC/cfg_rescale.
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-5-full");
        let p = &body["parameters"];
        assert_eq!(p["steps"], 23);
        assert_eq!(p["sampler"], "k_dpmpp_2m");
        assert_eq!(p["cfg_rescale"], 0.4);
        assert_eq!(p["characterPrompts"][0]["uc"], "hat");
        assert!(p.get("director_reference_images").is_some());

        // img2img also forces High effort.
        n.action = "img2img".into();
        i.input_image = Some("AAAA".into());
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-5-full");
        assert_eq!(body["parameters"]["steps"], 23);
        assert!(body["parameters"]
            .get("director_reference_images")
            .is_some());

        // infill drops Precise Reference on V5, so Medium effort remains active.
        n.action = "infill".into();
        i.mask_image = Some("BBBB".into());
        let body = build(&i, &n, v5()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-5-full-medium-inpainting");
        assert_eq!(body["parameters"]["steps"], 14);
        assert!(body["parameters"]
            .get("director_reference_images")
            .is_none());
    }

    #[test]
    fn v45_skips_outfits_downgrades_same_outfit_flags_and_keeps_infill() {
        let mut n = nai();
        n.vibes = vec![NovelAiVibe {
            encoding: Some("cached".into()),
            ..Default::default()
        }];
        n.director_references = vec![
            NovelAiDirectorReference {
                image: "outfitpng".into(),
                description: REF_DESC_OUTFIT.into(),
                strength: 1.0,
                fidelity: 0.5,
                enabled: true,
                ..Default::default()
            },
            NovelAiDirectorReference {
                image: "charpng".into(),
                description: REF_DESC_CHARACTER_MAIN_OUTFIT.into(),
                strength: 0.9,
                fidelity: 0.75,
                enabled: true,
                ..Default::default()
            },
            NovelAiDirectorReference {
                image: "bothpng".into(),
                description: REF_DESC_CHARACTER_STYLE_ANY_OUTFIT.into(),
                strength: 0.8,
                fidelity: 0.5,
                enabled: true,
                ..Default::default()
            },
        ];
        n.action = "infill".into();
        let mut i = input();
        i.input_image = Some("AAAA".into());
        i.mask_image = Some("BBBB".into());

        let body = build(&i, &n, v45()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-4-5-full-inpainting");
        let p = &body["parameters"];
        assert!(p.get("reference_image_multiple").is_none());
        assert_eq!(
            p["director_reference_images"],
            json!(["charpng", "bothpng"])
        );
        assert_eq!(
            p["director_reference_descriptions"][0]["caption"]["base_caption"],
            "character"
        );
        assert_eq!(
            p["director_reference_descriptions"][1]["caption"]["base_caption"],
            "character&style"
        );
        assert_eq!(
            p["director_reference_secondary_strength_values"],
            json!([0.25, 0.5])
        );
    }

    #[test]
    fn v45_with_only_outfit_reference_keeps_vibe_and_omits_director_arrays() {
        let mut n = nai();
        n.vibes = vec![NovelAiVibe {
            encoding: Some("cached".into()),
            strength: 0.6,
            ..Default::default()
        }];
        n.director_references = vec![NovelAiDirectorReference {
            image: "outfitpng".into(),
            description: REF_DESC_OUTFIT.into(),
            strength: 1.0,
            fidelity: 1.0,
            enabled: true,
            ..Default::default()
        }];
        let p = &build(&input(), &n, v45()).unwrap()["parameters"];
        assert_eq!(p["reference_image_multiple"], json!(["cached"]));
        assert!(p.get("director_reference_images").is_none());
    }

    #[test]
    fn disabled_director_references_are_skipped_and_allow_v5_medium_effort() {
        let parsed: NovelAiDirectorReference =
            serde_json::from_str(r#"{"image":"legacy","description":"character"}"#).unwrap();
        assert!(parsed.enabled);

        let mut n = medium(presets_on(1));
        n.director_references = vec![
            NovelAiDirectorReference {
                image: "muted".into(),
                description: REF_DESC_CHARACTER.into(),
                strength: 1.5,
                fidelity: 1.0,
                enabled: false,
                ..Default::default()
            },
            NovelAiDirectorReference {
                image: "active".into(),
                description: "style".into(),
                strength: 2.0,
                fidelity: 1.0,
                enabled: true,
                ..Default::default()
            },
        ];
        let body = build(&input(), &n, v5()).unwrap();
        assert_eq!(body["model"], "nai-diffusion-5-full");
        let p = &body["parameters"];
        assert_eq!(p["director_reference_images"], json!(["active"]));
        assert_eq!(p["director_reference_strength_values"], json!([2.0]));

        // When all entries are disabled, V5 Medium effort stays active and V4.5 keeps vibes.
        n.director_references[1].enabled = false;
        let medium_body = build(&input(), &n, v5()).unwrap();
        assert_eq!(medium_body["model"], "nai-diffusion-5-full-medium");
        assert_eq!(medium_body["parameters"]["steps"], 14);
        assert!(medium_body["parameters"]
            .get("director_reference_images")
            .is_none());

        n.vibes = vec![NovelAiVibe {
            encoding: Some("cached".into()),
            strength: 0.6,
            ..Default::default()
        }];
        let v45_body = build(&input(), &n, v45()).unwrap();
        assert_eq!(
            v45_body["parameters"]["reference_image_multiple"],
            json!(["cached"])
        );
        assert!(v45_body["parameters"]
            .get("director_reference_images")
            .is_none());
    }

    #[test]
    fn v5_curated_infill_uses_v45_curated_capabilities_and_presets() {
        let v5_curated = models::find("nai-diffusion-5-curated").unwrap();
        let mut n = nai();
        n.model = "nai-diffusion-5-curated".into();
        n.action = "infill".into();
        n.quality_toggle = true;
        n.quality_preset = QualityPreset::Light.index();
        n.uc_preset = UcPreset::Heavy.index();
        n.transparent_background = true;
        n.characters = (0..8)
            .map(|idx| NovelAiCharacter {
                prompt: format!("char {idx}"),
                enabled: true,
                ..Default::default()
            })
            .collect();

        let mut i = input();
        i.positive_prompt = "sign saying \"hello\"".into();
        i.input_image = Some("AAAA".into());
        i.mask_image = Some("BBBB".into());

        let infill_body = build(&i, &n, v5_curated).unwrap();
        assert_eq!(infill_body["model"], "nai-diffusion-4-5-curated-inpainting");
        let ip = &infill_body["parameters"];
        assert_eq!(ip["params_version"], 3);
        assert!(ip.get("straight_alpha").is_none());
        assert_eq!(ip["characterPrompts"].as_array().unwrap().len(), 6);
        let prompt_str = infill_body["input"].as_str().unwrap();
        assert!(!prompt_str.contains("transparent background"));
        assert!(!prompt_str.contains("\nText:"));
        assert!(prompt_str
            .ends_with("very aesthetic, masterpiece, no text, -0.8::feet::, rating:general"));
        let uc_str = ip["negative_prompt"].as_str().unwrap();
        assert!(uc_str.starts_with("blurry, lowres, upscaled"));
        assert!(!uc_str.contains("nsfw,"));

        // Plain txt2img on V5 Curated retains V5 capabilities and presets.
        n.action = "generate".into();
        let gen_body = build(&i, &n, v5_curated).unwrap();
        assert_eq!(gen_body["model"], "nai-diffusion-5-curated");
        let gp = &gen_body["parameters"];
        assert_eq!(gp["params_version"], 4);
        assert_eq!(gp["straight_alpha"], true);
        assert_eq!(gp["characterPrompts"].as_array().unwrap().len(), 8);
        assert!(gen_body["input"]
            .as_str()
            .unwrap()
            .contains("2.1::transparent background::"));
        assert!(gen_body["input"]
            .as_str()
            .unwrap()
            .contains("\nText: hello"));
    }
}
