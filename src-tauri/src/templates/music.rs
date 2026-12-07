//! Native ComfyUI music graphs for YuE2 (Comfy-Org/ComfyUI#16250),
//! ACE-Step 1.5, and local MiniMax Music 3.
//! Audio has its own terminal node and must not enter finish_workflow's image chain.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const ENGINE_YUE2: &str = "yue2";
pub const ENGINE_ACE_STEP_15: &str = "ace_step_15";
pub const ENGINE_MINIMAX_MUSIC_3: &str = "minimax_music_3";

fn default_engine() -> String {
    ENGINE_YUE2.to_string()
}

fn default_planning() -> String {
    "full".to_string()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicTask {
    #[default]
    Audio,
    Plan,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicSampling {
    pub temperature: f64,
    pub top_p: f64,
    pub top_k: u32,
    pub repetition_penalty: f64,
    pub cfg_scale: f64,
    pub max_abc_tokens: u32,
}

impl Default for MusicSampling {
    fn default() -> Self {
        Self {
            temperature: 1.0,
            top_p: 0.95,
            top_k: 100,
            repetition_penalty: 1.2,
            cfg_scale: -1.0,
            max_abc_tokens: 8192,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicParams {
    #[serde(default = "default_engine")]
    pub engine: String,
    pub checkpoint: String,
    pub style: String,
    #[serde(default)]
    pub lyrics: String,
    #[serde(default = "default_planning")]
    pub planning: String,
    #[serde(default)]
    pub abc: String,
    #[serde(default)]
    pub cover: bool,
    pub max_duration: f64,
    pub steps: u32,
    #[serde(with = "crate::comfyui::types::seed_string")]
    pub seed: i64,
    #[serde(default)]
    pub task: MusicTask,
    #[serde(default)]
    pub sampling: MusicSampling,
    #[serde(default)]
    pub text_encoder: Option<String>,
    #[serde(default)]
    pub text_encoder_2: Option<String>,
    #[serde(default)]
    pub vae: Option<String>,
    #[serde(default)]
    pub bpm: Option<u32>,
    #[serde(default)]
    pub timesignature: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub keyscale: Option<String>,
    #[serde(default)]
    pub generate_audio_codes: Option<bool>,
    #[serde(default)]
    pub dit_cfg: Option<f64>,
}

impl Default for MusicParams {
    fn default() -> Self {
        Self {
            engine: default_engine(),
            checkpoint: String::new(),
            style: String::new(),
            lyrics: String::new(),
            planning: default_planning(),
            abc: String::new(),
            cover: false,
            max_duration: 120.0,
            steps: 32,
            seed: -1,
            task: MusicTask::Audio,
            sampling: MusicSampling::default(),
            text_encoder: None,
            text_encoder_2: None,
            vae: None,
            bpm: None,
            timesignature: None,
            language: None,
            keyscale: None,
            generate_audio_codes: None,
            dit_cfg: None,
        }
    }
}

pub const EXTENDED_NODES: &[&str] = &["MooshieYuE2Plan", "MooshieYuE2Music"];
pub const COVER_NODES: &[&str] = &[
    "AudioEncoderLoader",
    "SheetSage2AudioToABC",
    "MooshieMusicLoadAudio",
    "PreviewAny",
];

pub const REQUIRED_NODES: &[&str] = &[
    "CheckpointLoaderSimple",
    "YuE2GenerateABC",
    "YuE2GenerateMusic",
    "EmptyYuE2LatentAudio",
    "KSampler",
    "VAEDecodeAudioTiled",
    "SaveAudio",
    "PreviewAny",
];

pub const ACE_STEP_15_REQUIRED_NODES: &[&str] = &[
    "CheckpointLoaderSimple",
    "UNETLoader",
    "DualCLIPLoader",
    "CLIPLoader",
    "VAELoader",
    "TextEncodeAceStepAudio1.5",
    "ConditioningZeroOut",
    "EmptyAceStep1.5LatentAudio",
    "KSampler",
    "VAEDecodeAudio",
    "SaveAudio",
    "PreviewAny",
];

pub const MINIMAX_MUSIC_3_REQUIRED_NODES: &[&str] = &[
    "UNETLoader",
    "CLIPLoader",
    "VAELoader",
    "MiniMaxMusic3TextEncode",
    "ConditioningZeroOut",
    "EmptyMiniMaxMusic3LatentAudio",
    "KSampler",
    "VAEDecodeAudioTiled",
    "SaveAudio",
    "PreviewAny",
];

pub const ACE_TIME_SIGNATURES: &[&str] = &["2", "3", "4", "6"];
pub const ACE_LANGUAGES: &[&str] = &[
    "ar", "az", "bg", "bn", "ca", "cs", "da", "de", "el", "en", "es", "fa", "fi", "fr", "he", "hi",
    "hr", "ht", "hu", "id", "is", "it", "ja", "ko", "la", "lt", "ms", "ne", "nl", "no", "pa", "pl",
    "pt", "ro", "ru", "sa", "sk", "sr", "sv", "sw", "ta", "te", "th", "tl", "tr", "uk", "ur", "vi",
    "yue", "zh", "unknown",
];

pub fn is_valid_ace_keyscale(value: &str) -> bool {
    let Some((root, quality)) = value.split_once(' ') else {
        return false;
    };
    matches!(quality, "major" | "minor")
        && matches!(
            root,
            "C" | "C#"
                | "Db"
                | "D"
                | "D#"
                | "Eb"
                | "E"
                | "F"
                | "F#"
                | "Gb"
                | "G"
                | "G#"
                | "Ab"
                | "A"
                | "A#"
                | "Bb"
                | "B"
        )
}

fn non_empty_opt(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

pub fn validate(params: &MusicParams) -> Result<(), String> {
    if !matches!(
        params.engine.as_str(),
        ENGINE_YUE2 | ENGINE_ACE_STEP_15 | ENGINE_MINIMAX_MUSIC_3
    ) {
        return Err("Music engine must be yue2, ace_step_15, or minimax_music_3.".into());
    }
    if params.style.trim().is_empty() {
        return Err(
            "Enter a music style description. Leave lyrics blank for instrumental music.".into(),
        );
    }
    if params.style.len() > 16_384 || params.lyrics.len() > 65_536 || params.abc.len() > 131_072 {
        return Err("Music style, lyrics, or score exceeds the input size limit.".into());
    }
    if !(1..=100).contains(&params.steps) || params.seed < -1 {
        return Err("Use 1-100 steps and a seed of -1 (random) or a non-negative integer.".into());
    }
    if let Some(cfg) = params.dit_cfg {
        if !cfg.is_finite() || !(0.0..=30.0).contains(&cfg) {
            return Err("DiT CFG must be between 0 and 30.".into());
        }
    }

    match params.engine.as_str() {
        ENGINE_YUE2 => {
            if params.checkpoint.trim().is_empty()
                || !params.checkpoint.to_lowercase().contains("yue2")
            {
                return Err("Select a YuE2 checkpoint from ComfyUI's checkpoints folder.".into());
            }
            if !matches!(params.planning.as_str(), "full" | "melody" | "off") {
                return Err("YuE2 planning must be full, melody, or off.".into());
            }
            if params.planning == "off" && !params.abc.trim().is_empty() {
                return Err("Choose full or melody planning to use an ABC score.".into());
            }
            if params.cover {
                if params.planning == "off" {
                    return Err("Song covers require melody or full planning.".into());
                }
                validate_score_input(&params.abc, params.planning == "melody")?;
            }
            if params.task == MusicTask::Plan && (params.planning == "off" || params.cover) {
                return Err(
                    "Score generation requires full or melody planning for an original song."
                        .into(),
                );
            }
            if !params.max_duration.is_finite() || !(1.0..=360.0).contains(&params.max_duration) {
                return Err("YuE2 maximum duration must be between 1 and 360 seconds.".into());
            }
            let s = &params.sampling;
            if !(0.0..=5.0).contains(&s.temperature)
                || !(0.01..=1.0).contains(&s.top_p)
                || !(1..=32768).contains(&s.top_k)
                || !(0.01..=10.0).contains(&s.repetition_penalty)
                || !(s.cfg_scale == -1.0 || (0.0..=20.0).contains(&s.cfg_scale))
                || !(1..=20000).contains(&s.max_abc_tokens)
            {
                return Err("Invalid YuE2 advanced sampling settings.".into());
            }
        }
        ENGINE_ACE_STEP_15 => {
            if params.task == MusicTask::Plan || params.cover {
                return Err("Score planning and covers are supported on YuE2 only.".into());
            }
            if params.checkpoint.trim().is_empty() {
                return Err("Select an ACE-Step 1.5 checkpoint or diffusion model.".into());
            }
            if !params.max_duration.is_finite() || !(1.0..=1000.0).contains(&params.max_duration) {
                return Err("ACE-Step 1.5 duration must be between 1 and 1000 seconds.".into());
            }
            if let Some(bpm) = params.bpm {
                if !(10..=300).contains(&bpm) {
                    return Err("BPM must be between 10 and 300.".into());
                }
            }
            if let Some(ts) = non_empty_opt(&params.timesignature) {
                if !ACE_TIME_SIGNATURES.contains(&ts) {
                    return Err("Time signature must be 2, 3, 4, or 6.".into());
                }
            }
            if let Some(lang) = non_empty_opt(&params.language) {
                if !ACE_LANGUAGES.contains(&lang) {
                    return Err(format!("Unsupported ACE-Step 1.5 language '{lang}'."));
                }
            }
            if let Some(ks) = non_empty_opt(&params.keyscale) {
                if !is_valid_ace_keyscale(ks) {
                    return Err(format!("Unsupported ACE-Step 1.5 key/scale '{ks}'."));
                }
            }
            let has_te1 = non_empty_opt(&params.text_encoder).is_some();
            let has_te2 = non_empty_opt(&params.text_encoder_2).is_some();
            let has_vae = non_empty_opt(&params.vae).is_some();
            if has_te2 && !has_te1 {
                return Err(
                    "Select a primary text encoder before choosing a second text encoder.".into(),
                );
            }
            if has_te1 != has_vae {
                return Err(
                    "ACE-Step 1.5 split models require both a text encoder and a VAE.".into(),
                );
            }
        }
        ENGINE_MINIMAX_MUSIC_3 => {
            if params.task == MusicTask::Plan || params.cover {
                return Err("Score planning and covers are supported on YuE2 only.".into());
            }
            if params.checkpoint.trim().is_empty() {
                return Err("Select a MiniMax Music 3 diffusion model.".into());
            }
            if !params.max_duration.is_finite() || !(1.0..=360.0).contains(&params.max_duration) {
                return Err(
                    "MiniMax Music 3 maximum duration must be between 1 and 360 seconds.".into(),
                );
            }
            if non_empty_opt(&params.text_encoder).is_none() {
                return Err("Select a MiniMax Music 3 text encoder.".into());
            }
            if non_empty_opt(&params.vae).is_none() {
                return Err("Select the MiniMax Music 3 VAE (minimax_music3_dav).".into());
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

pub fn validate_cover_score(abc: &str) -> Result<(), String> {
    validate_score_input(abc, true)
}

fn validate_score_input(abc: &str, melody_only: bool) -> Result<(), String> {
    use std::sync::LazyLock;
    static HEADER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^\s*(?:[A-Za-z]:|%)").unwrap());
    static TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"\[[A-Za-z]:[^\]]*\]|%.*|"(?:\\.|[^"\\])*""#).unwrap()
    });
    let has_x = abc.lines().any(|line| {
        line.trim()
            .strip_prefix("X:")
            .is_some_and(|s| s.trim().starts_with(|c: char| c.is_ascii_digit()))
    });
    let has_key = abc.lines().any(|line| {
        line.trim()
            .strip_prefix("K:")
            .is_some_and(|s| !s.trim().is_empty())
    });
    let mut has_notes = false;
    let mut has_chords = false;
    for line in abc.lines().filter(|line| !HEADER.is_match(line)) {
        let body = TOKENS.replace_all(line, |caps: &regex::Captures| {
            let token = &caps[0];
            if token.starts_with('"') && !token.chars().nth(1).is_some_and(|c| "^_<>@".contains(c))
            {
                has_chords = true;
            }
            ""
        });
        has_notes |= body.chars().any(|c| matches!(c, 'A'..='G' | 'a'..='g'));
    }
    if abc.len() > 131_072 || !has_x || !has_key || !has_notes {
        return Err("Import or enter a melody ABC score with X: and K: headers and musical notes, then review it before generating a cover.".into());
    }
    if melody_only && has_chords {
        return Err("Remove chord symbols from the cover score so the accompaniment can adapt to the new style.".into());
    }
    Ok(())
}

pub fn build(params: &MusicParams, seed: i64) -> Value {
    match params.engine.as_str() {
        ENGINE_ACE_STEP_15 => build_ace_step_15(params, seed),
        ENGINE_MINIMAX_MUSIC_3 => build_minimax_music_3(params, seed),
        _ => build_with_capabilities(params, seed, false),
    }
}

pub fn build_ace_step_15(params: &MusicParams, seed: i64) -> Value {
    let use_checkpoint = non_empty_opt(&params.text_encoder).is_none()
        && non_empty_opt(&params.text_encoder_2).is_none()
        && non_empty_opt(&params.vae).is_none();
    build_ace_step_15_with_loader(params, seed, use_checkpoint)
}

pub fn build_ace_step_15_with_loader(
    params: &MusicParams,
    seed: i64,
    use_checkpoint: bool,
) -> Value {
    let instrumental = params.lyrics.trim().is_empty();
    let lyrics = if instrumental {
        "[Instrumental]"
    } else {
        params.lyrics.trim()
    };
    let mut graph = serde_json::Map::new();
    let (model_src, clip_src, vae_src) = if use_checkpoint {
        graph.insert(
            "1".into(),
            json!({"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": params.checkpoint}}),
        );
        (json!(["1", 0]), json!(["1", 1]), json!(["1", 2]))
    } else {
        graph.insert(
            "1".into(),
            json!({"class_type": "UNETLoader", "inputs": {"unet_name": params.checkpoint, "weight_dtype": "default"}}),
        );
        let te1 = non_empty_opt(&params.text_encoder).unwrap_or("");
        if let Some(te2) = non_empty_opt(&params.text_encoder_2) {
            graph.insert(
                "13".into(),
                json!({"class_type": "DualCLIPLoader", "inputs": {
                    "clip_name1": te1,
                    "clip_name2": te2,
                    "type": "ace",
                    "device": "default"
                }}),
            );
        } else {
            graph.insert(
                "13".into(),
                json!({"class_type": "CLIPLoader", "inputs": {
                    "clip_name": te1,
                    "type": "ace",
                    "device": "default"
                }}),
            );
        }
        graph.insert(
            "14".into(),
            json!({"class_type": "VAELoader", "inputs": {"vae_name": non_empty_opt(&params.vae).unwrap_or("")}}),
        );
        (json!(["1", 0]), json!(["13", 0]), json!(["14", 0]))
    };

    graph.insert(
        "3".into(),
        json!({"class_type": "TextEncodeAceStepAudio1.5", "inputs": {
            "clip": clip_src,
            "tags": params.style.trim(),
            "lyrics": lyrics,
            "seed": seed,
            "bpm": params.bpm.unwrap_or(120),
            "duration": params.max_duration,
            "timesignature": non_empty_opt(&params.timesignature).unwrap_or("4"),
            "language": non_empty_opt(&params.language).unwrap_or("en"),
            "keyscale": non_empty_opt(&params.keyscale).unwrap_or("C major"),
            "generate_audio_codes": params.generate_audio_codes.unwrap_or(true),
            "cfg_scale": 2.0,
            "temperature": 0.85,
            "top_p": 0.9,
            "top_k": 0,
            "min_p": 0.0
        }}),
    );
    graph.insert(
        "7".into(),
        json!({"class_type": "ConditioningZeroOut", "inputs": {"conditioning": ["3", 0]}}),
    );
    graph.insert(
        "4".into(),
        json!({"class_type": "EmptyAceStep1.5LatentAudio", "inputs": {
            "seconds": params.max_duration,
            "batch_size": 1
        }}),
    );
    graph.insert(
        "5".into(),
        json!({"class_type": "KSampler", "inputs": {
            "model": model_src,
            "positive": ["3", 0],
            "negative": ["7", 0],
            "latent_image": ["4", 0],
            "seed": seed,
            "steps": params.steps,
            "cfg": params.dit_cfg.unwrap_or(1.0),
            "sampler_name": "euler",
            "scheduler": "simple",
            "denoise": 1.0
        }}),
    );
    graph.insert(
        "6".into(),
        json!({"class_type": "VAEDecodeAudio", "inputs": {
            "samples": ["5", 0],
            "vae": vae_src
        }}),
    );
    graph.insert(
        "8".into(),
        json!({"class_type": "SaveAudio", "inputs": {
            "audio": ["6", 0],
            "filename_prefix": "audio/mooshie_acestep15"
        }}),
    );
    graph.insert(
        "12".into(),
        json!({"class_type": "PreviewAny", "inputs": {"source": json!({
            "kind": "audio",
            "score_source": "none",
            "engine": ENGINE_ACE_STEP_15,
            "generated_seconds": params.max_duration,
        }).to_string()}}),
    );
    Value::Object(graph)
}

pub fn build_minimax_music_3(params: &MusicParams, seed: i64) -> Value {
    let instrumental = params.lyrics.trim().is_empty();
    let lyrics = if instrumental {
        "[Instrumental]"
    } else {
        params.lyrics.trim()
    };
    json!({
        "1": {"class_type": "UNETLoader", "inputs": {
            "unet_name": params.checkpoint,
            "weight_dtype": "default"
        }},
        "13": {"class_type": "CLIPLoader", "inputs": {
            "clip_name": non_empty_opt(&params.text_encoder).unwrap_or(""),
            "type": "minimax",
            "device": "default"
        }},
        "14": {"class_type": "VAELoader", "inputs": {
            "vae_name": non_empty_opt(&params.vae).unwrap_or("")
        }},
        "3": {"class_type": "MiniMaxMusic3TextEncode", "inputs": {
            "clip": ["13", 0],
            "caption": params.style.trim(),
            "lyrics": lyrics,
            "seed": seed,
            "max_duration": params.max_duration,
            "cfg_scale": 1.5,
            "top_k": 50
        }},
        "7": {"class_type": "ConditioningZeroOut", "inputs": {
            "conditioning": ["3", 0]
        }},
        "4": {"class_type": "EmptyMiniMaxMusic3LatentAudio", "inputs": {
            "seconds": ["3", 1],
            "batch_size": 1
        }},
        "5": {"class_type": "KSampler", "inputs": {
            "model": ["1", 0],
            "positive": ["3", 0],
            "negative": ["7", 0],
            "latent_image": ["4", 0],
            "seed": seed,
            "steps": params.steps,
            "cfg": params.dit_cfg.unwrap_or(1.7),
            "sampler_name": "euler",
            "scheduler": "simple",
            "denoise": 1.0
        }},
        "6": {"class_type": "VAEDecodeAudioTiled", "inputs": {
            "samples": ["5", 0],
            "vae": ["14", 0],
            "tile_size": 1536,
            "overlap": 64
        }},
        "8": {"class_type": "SaveAudio", "inputs": {
            "audio": ["6", 0],
            "filename_prefix": "audio/mooshie_mm3"
        }},
        "12": {"class_type": "PreviewAny", "inputs": {"source": json!({
            "kind": "audio",
            "score_source": "none",
            "engine": ENGINE_MINIMAX_MUSIC_3,
            "generated_seconds": params.max_duration,
        }).to_string()}}
    })
}

pub fn build_with_capabilities(params: &MusicParams, seed: i64, extended: bool) -> Value {
    let sampling = &params.sampling;
    // Empty lyrics explicitly request an instrumental in both planning and audio
    // generation. Keep the user's saved style/lyrics intact for editing and reuse.
    let instrumental = params.lyrics.trim().is_empty();
    let style = if instrumental {
        format!(
            "{}\nPurely instrumental music. Instruments only; no vocals, singing, speech, humming or choir.",
            params.style.trim()
        )
    } else {
        params.style.clone()
    };
    let lyrics = if instrumental { "" } else { &params.lyrics };
    let mut graph = json!({
        "1": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": params.checkpoint}},
        "3": {"class_type": "YuE2GenerateMusic", "inputs": {
            "clip": ["1", 1], "style": style, "lyrics": lyrics,
            "abc": "", "seed": seed,
            "mode": if params.planning == "melody" { "melody" } else { "full" },
            "max_duration": params.max_duration,
            "temperature": sampling.temperature, "top_p": sampling.top_p,
            "top_k": sampling.top_k, "repetition_penalty": sampling.repetition_penalty
        }},
        "4": {"class_type": "EmptyYuE2LatentAudio", "inputs": {"seconds": ["3", 1], "batch_size": 1}},
        "5": {"class_type": "KSampler", "inputs": {
            "model": ["1", 0], "positive": ["3", 0], "negative": ["3", 0],
            "latent_image": ["4", 0], "seed": seed, "steps": params.steps,
            "cfg": 1.0, "sampler_name": "dpm_2", "scheduler": "sgm_uniform", "denoise": 1.0
        }},
        "6": {"class_type": "VAEDecodeAudioTiled", "inputs": {
            "samples": ["5", 0], "vae": ["1", 2], "tile_size": 1920, "overlap": 128
        }},
        "8": {"class_type": "SaveAudio", "inputs": {
            "audio": ["6", 0], "filename_prefix": "audio/mooshie_yue2"
        }}
    });
    if extended {
        graph["3"]["class_type"] = json!("MooshieYuE2Music");
        graph["3"]["inputs"]["cfg_scale"] = json!(sampling.cfg_scale);
        graph["10"] = json!({"class_type": "PreviewAny", "inputs": {"source": ["3", 2]}});
    }
    // The native music node selects off mode when abc is empty. It does not
    // accept "off" as a mode widget value.
    if params.planning != "off" {
        let score = if params.abc.trim().is_empty() || params.task == MusicTask::Plan {
            graph["2"] = json!({"class_type": if extended { "MooshieYuE2Plan" } else { "YuE2GenerateABC" }, "inputs": {
                "clip": ["1", 1], "style": style, "lyrics": lyrics,
                "seed": seed, "mode": params.planning, "max_abc_tokens": sampling.max_abc_tokens
            }});
            if extended {
                graph["11"] = json!({"class_type": "PreviewAny", "inputs": {"source": ["2", 1]}});
            }
            json!(["2", 0])
        } else {
            json!(params.abc)
        };
        graph["3"]["inputs"]["abc"] = score.clone();
        graph["9"] = json!({"class_type": "PreviewAny", "inputs": {"source": score}});
    }
    graph["12"] = json!({"class_type": "PreviewAny", "inputs": {"source": json!({
        "kind": if params.task == MusicTask::Plan { "plan" } else { "audio" },
        "score_source": if params.planning == "off" { "none" } else if params.task == MusicTask::Plan || params.abc.trim().is_empty() { "generated" } else { "provided" },
    }).to_string()}});
    if params.task == MusicTask::Plan {
        for node in ["3", "4", "5", "6", "8", "10"] {
            graph.as_object_mut().unwrap().remove(node);
        }
    }
    graph
}

pub fn build_transcription(encoder: &str, audio: &str, mode: &str) -> Value {
    json!({
        "1": {"class_type": "AudioEncoderLoader", "inputs": {"audio_encoder_name": encoder}},
        "2": {"class_type": "MooshieMusicLoadAudio", "inputs": {"audio": audio}},
        "3": {"class_type": "SheetSage2AudioToABC", "inputs": {"audio_encoder": ["1", 0], "audio": ["2", 0], "mode": mode}},
        "9": {"class_type": "PreviewAny", "inputs": {"source": ["3", 0]}},
        "12": {"class_type": "PreviewAny", "inputs": {"source": "{\"kind\":\"transcription\",\"score_source\":\"transcribed\"}"}}
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn params() -> MusicParams {
        MusicParams {
            checkpoint: "yue2_3b_bf16.safetensors".into(),
            style: "folk".into(),
            lyrics: "[verse]\nMorning light".into(),
            planning: "full".into(),
            abc: "".into(),
            cover: false,
            max_duration: 120.0,
            steps: 32,
            seed: -1,
            task: MusicTask::Audio,
            sampling: MusicSampling::default(),
            ..Default::default()
        }
    }
    #[test]
    fn blank_lyrics_request_instrumental_plans_and_audio_without_mutating_inputs() {
        for lyrics in ["", " \n\t "] {
            for extended in [false, true] {
                for planning in ["full", "melody", "off"] {
                    for task in [MusicTask::Audio, MusicTask::Plan] {
                        if task == MusicTask::Plan && planning == "off" {
                            continue;
                        }
                        let mut p = params();
                        p.lyrics = lyrics.into();
                        p.planning = planning.into();
                        p.task = task;
                        assert!(validate(&p).is_ok());
                        let graph = build_with_capabilities(&p, 42, extended);
                        for id in ["2", "3"] {
                            if let Some(node) = graph.get(id) {
                                assert_eq!(node["inputs"]["lyrics"], "");
                                let style = node["inputs"]["style"].as_str().unwrap();
                                assert!(style.starts_with("folk"));
                                assert!(style.contains("Purely instrumental"));
                                assert!(style.contains("no vocals"));
                            }
                        }
                        assert_eq!(p.lyrics, lyrics);
                        assert_eq!(p.style, "folk");
                    }
                }
                let mut p = params();
                p.lyrics = lyrics.into();
                p.cover = true;
                p.planning = "melody".into();
                p.abc = "X:1\nK:C\nCDEF".into();
                assert!(validate(&p).is_ok());
                let graph = build_with_capabilities(&p, 42, extended);
                assert!(graph.get("2").is_none());
                assert_eq!(graph["3"]["inputs"]["abc"], p.abc);
                assert_eq!(graph["3"]["inputs"]["lyrics"], "");
                assert!(graph["3"]["inputs"]["style"]
                    .as_str()
                    .unwrap()
                    .contains("no vocals"));
            }
        }
        let p = params();
        let graph = build(&p, 42);
        for id in ["2", "3"] {
            assert_eq!(graph[id]["inputs"]["style"], p.style);
            assert_eq!(graph[id]["inputs"]["lyrics"], p.lyrics);
        }
        let mut omitted = serde_json::to_value(&p).unwrap();
        omitted.as_object_mut().unwrap().remove("lyrics");
        assert!(serde_json::from_value::<MusicParams>(omitted)
            .unwrap()
            .lyrics
            .is_empty());
        let mut missing_style = p;
        missing_style.style = " ".into();
        missing_style.lyrics.clear();
        assert!(validate(&missing_style).is_err());
    }

    #[test]
    fn reviewed_plans_have_no_audio_nodes_and_never_reuse_old_abc() {
        let mut p = params();
        p.task = MusicTask::Plan;
        p.abc = "old draft".into();
        for extended in [false, true] {
            let graph = build_with_capabilities(&p, 7, extended);
            assert!(graph.get("2").is_some());
            assert_eq!(graph["9"]["inputs"]["source"], json!(["2", 0]));
            for node in graph.as_object().unwrap().values() {
                assert!(![
                    "KSampler",
                    "SaveAudio",
                    "MooshieYuE2Music",
                    "YuE2GenerateMusic"
                ]
                .contains(&node["class_type"].as_str().unwrap()));
            }
            assert_eq!(graph.get("11").is_some(), extended);
        }
        p.cover = true;
        assert!(validate(&p).is_err());
        p.cover = false;
        p.planning = "off".into();
        p.abc.clear();
        assert!(validate(&p).is_err());
    }

    #[test]
    fn fidelity_sampling_and_receipts_use_correct_stages() {
        let mut p = params();
        p.cover = true;
        p.abc = "X:1\nK:C\n\"Cmaj7\"CDEF".into();
        assert!(validate(&p).is_ok());
        p.planning = "melody".into();
        assert!(validate(&p).is_err());
        p.planning = "full".into();
        p.sampling.cfg_scale = 1.3;
        p.sampling.temperature = 0.8;
        let graph = build_with_capabilities(&p, 42, true);
        assert!(graph.get("2").is_none());
        assert_eq!(graph["3"]["inputs"]["cfg_scale"], 1.3);
        assert_eq!(graph["3"]["inputs"]["temperature"], 0.8);
        assert_eq!(graph["5"]["inputs"]["cfg"], 1.0);
        assert_eq!(graph["10"]["inputs"]["source"], json!(["3", 2]));
        let fallback = build_with_capabilities(&p, 42, false);
        assert!(fallback["3"]["inputs"].get("cfg_scale").is_none());
        assert!(fallback.get("10").is_none());
        for invalid in [f64::NAN, f64::INFINITY, -0.1, 5.1] {
            p.sampling.temperature = invalid;
            assert!(validate(&p).is_err());
        }
        p.sampling = MusicSampling::default();
        p.sampling.max_abc_tokens = 20001;
        assert!(validate(&p).is_err());
    }

    #[test]
    fn transcription_uses_native_encoder_and_list_score_output() {
        let graph = build_transcription(
            "sheetsage2_bf16.safetensors",
            "mooshie_cover_test.wav",
            "full",
        );
        assert_eq!(
            graph["1"]["inputs"]["audio_encoder_name"],
            "sheetsage2_bf16.safetensors"
        );
        assert_eq!(graph["3"]["inputs"]["audio"], json!(["2", 0]));
        assert_eq!(graph["3"]["inputs"]["mode"], "full");
        assert_eq!(graph["9"]["inputs"]["source"], json!(["3", 0]));
        assert!(graph.get("8").is_none());
    }

    #[test]
    fn native_workflow_uses_actual_duration_and_audio_ports() {
        let graph = build(&params(), i64::MAX);
        assert_eq!(graph["3"]["inputs"]["abc"], json!(["2", 0]));
        assert_eq!(graph["4"]["inputs"]["seconds"], json!(["3", 1]));
        assert_eq!(graph["6"]["inputs"]["vae"], json!(["1", 2]));
        assert_eq!(graph["5"]["inputs"]["seed"], json!(i64::MAX));
        assert_eq!(graph["8"]["class_type"], "SaveAudio");
        for node in graph.as_object().unwrap().values() {
            assert!(!node["class_type"].as_str().unwrap().contains("Image"));
            for input in node["inputs"].as_object().unwrap().values() {
                if let Some(link) = input.as_array() {
                    assert!(
                        graph.get(link[0].as_str().unwrap()).is_some(),
                        "dangling link"
                    );
                }
            }
        }
    }
    #[test]
    fn custom_score_and_off_mode_do_not_generate_a_plan() {
        let mut p = params();
        p.abc = "X:1\nK:C\nCDEF".into();
        let graph = build(&p, 1);
        assert!(graph.get("2").is_none());
        assert_eq!(graph["3"]["inputs"]["abc"], p.abc);
        p.planning = "off".into();
        assert!(validate(&p).is_err());
        p.abc.clear();
        let graph = build(&p, 1);
        assert!(validate(&p).is_ok());
        assert!(graph.get("2").is_none() && graph.get("9").is_none());
        assert_eq!(graph["3"]["inputs"]["abc"], "");
        assert_eq!(graph["3"]["inputs"]["mode"], "full");
    }
    #[test]
    fn covers_require_a_chord_free_melody_and_skip_score_generation() {
        let mut p = params();
        p.cover = true;
        assert!(validate(&p).is_err());
        p.planning = "melody".into();
        assert!(validate(&p).is_err());
        p.abc = "X:1\nV:Vocal name=\"Voice\"\nK:C\nC2 D2 [V:Ins name=\"Piano\"] \"^softly\"E2 % \"Am\" comment".into();
        assert!(validate(&p).is_ok());
        let graph = build(&p, 42);
        assert!(graph.get("2").is_none());
        assert_eq!(graph["3"]["inputs"]["mode"], "melody");
        assert_eq!(graph["3"]["inputs"]["abc"], p.abc);
        assert_eq!(graph["9"]["inputs"]["source"], p.abc);
        for bad in [
            "X:1\nK:C\n\"Am\"C2 D2",
            "X:1\nK:C\n% CDEF",
            "X:1\nK:C\n[V:Vocal] z8",
            "not a score",
        ] {
            p.abc = bad.into();
            assert!(validate(&p).is_err(), "{bad}");
        }
        let mut old = serde_json::to_value(params()).unwrap();
        old.as_object_mut().unwrap().remove("cover");
        assert!(!serde_json::from_value::<MusicParams>(old).unwrap().cover);
    }
    #[test]
    fn rejects_invalid_limits_and_preserves_seed_precision() {
        let mut p = params();
        for duration in [0.0, 361.0, f64::NAN, f64::INFINITY] {
            p.max_duration = duration;
            assert!(validate(&p).is_err());
        }
        p = params();
        p.seed = i64::MAX;
        let encoded = serde_json::to_value(&p).unwrap();
        assert_eq!(encoded["seed"], i64::MAX.to_string());
        assert_eq!(
            serde_json::from_value::<MusicParams>(encoded).unwrap().seed,
            i64::MAX
        );
    }

    fn assert_valid_graph_links(graph: &Value) {
        for node in graph.as_object().unwrap().values() {
            assert!(!node["class_type"].as_str().unwrap().contains("Image"));
            for input in node["inputs"].as_object().unwrap().values() {
                if let Some(link) = input.as_array() {
                    assert!(
                        graph.get(link[0].as_str().unwrap()).is_some(),
                        "dangling link: {link:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn ace_step_15_builds_aio_and_split_graphs_and_validates_fields() {
        let legacy_json = json!({
            "checkpoint": "yue2_3b_bf16.safetensors",
            "style": "folk",
            "planning": "full",
            "abc": "",
            "max_duration": 120.0,
            "steps": 32,
            "seed": "-1"
        });
        let parsed_legacy: MusicParams = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(parsed_legacy.engine, ENGINE_YUE2);
        assert!(parsed_legacy.bpm.is_none());

        let aio = MusicParams {
            engine: ENGINE_ACE_STEP_15.into(),
            checkpoint: "ace_step_1.5_turbo_aio.safetensors".into(),
            style: "neo-soul, warm Rhodes, 96 bpm".into(),
            lyrics: "".into(),
            max_duration: 90.0,
            steps: 8,
            bpm: Some(96),
            timesignature: Some("4".into()),
            language: Some("en".into()),
            keyscale: Some("E minor".into()),
            generate_audio_codes: Some(true),
            ..Default::default()
        };
        assert!(validate(&aio).is_ok());
        let aio_graph = build(&aio, 123);
        assert_eq!(aio_graph["1"]["class_type"], "CheckpointLoaderSimple");
        assert_eq!(
            aio_graph["1"]["inputs"]["ckpt_name"],
            "ace_step_1.5_turbo_aio.safetensors"
        );
        assert_eq!(aio_graph["3"]["class_type"], "TextEncodeAceStepAudio1.5");
        assert_eq!(aio_graph["3"]["inputs"]["clip"], json!(["1", 1]));
        assert_eq!(aio_graph["3"]["inputs"]["lyrics"], "[Instrumental]");
        assert_eq!(aio_graph["3"]["inputs"]["bpm"], 96);
        assert_eq!(aio_graph["3"]["inputs"]["timesignature"], "4");
        assert_eq!(aio_graph["3"]["inputs"]["keyscale"], "E minor");
        assert_eq!(aio_graph["3"]["inputs"]["generate_audio_codes"], true);
        assert_eq!(aio_graph["4"]["class_type"], "EmptyAceStep1.5LatentAudio");
        assert_eq!(aio_graph["4"]["inputs"]["seconds"], 90.0);
        assert_eq!(aio_graph["7"]["class_type"], "ConditioningZeroOut");
        assert_eq!(aio_graph["5"]["inputs"]["cfg"], 1.0);
        assert_eq!(aio_graph["5"]["inputs"]["sampler_name"], "euler");
        assert_eq!(aio_graph["5"]["inputs"]["scheduler"], "simple");
        assert_eq!(aio_graph["6"]["class_type"], "VAEDecodeAudio");
        assert_eq!(aio_graph["6"]["inputs"]["vae"], json!(["1", 2]));
        assert_eq!(
            aio_graph["8"]["inputs"]["filename_prefix"],
            "audio/mooshie_acestep15"
        );
        assert_valid_graph_links(&aio_graph);

        let split = MusicParams {
            engine: ENGINE_ACE_STEP_15.into(),
            checkpoint: "acestep_v1.5_turbo.safetensors".into(),
            style: "j-pop, upbeat".into(),
            lyrics: "[verse]\nBlue sky".into(),
            max_duration: 480.0,
            steps: 8,
            dit_cfg: Some(1.5),
            text_encoder: Some("qwen_0.6b_ace15.safetensors".into()),
            text_encoder_2: Some("qwen_1.7b_ace15.safetensors".into()),
            vae: Some("ace_1.5_vae.safetensors".into()),
            language: Some("ja".into()),
            ..Default::default()
        };
        assert!(validate(&split).is_ok());
        let split_graph = build(&split, 77);
        assert_eq!(split_graph["1"]["class_type"], "UNETLoader");
        assert_eq!(split_graph["13"]["class_type"], "DualCLIPLoader");
        assert_eq!(split_graph["13"]["inputs"]["type"], "ace");
        assert_eq!(
            split_graph["13"]["inputs"]["clip_name1"],
            "qwen_0.6b_ace15.safetensors"
        );
        assert_eq!(
            split_graph["13"]["inputs"]["clip_name2"],
            "qwen_1.7b_ace15.safetensors"
        );
        assert_eq!(split_graph["14"]["class_type"], "VAELoader");
        assert_eq!(split_graph["3"]["inputs"]["clip"], json!(["13", 0]));
        assert_eq!(split_graph["3"]["inputs"]["lyrics"], "[verse]\nBlue sky");
        assert_eq!(split_graph["5"]["inputs"]["cfg"], 1.5);
        assert_eq!(split_graph["6"]["inputs"]["vae"], json!(["14", 0]));
        assert_valid_graph_links(&split_graph);

        let single_enc = MusicParams {
            text_encoder_2: None,
            ..split.clone()
        };
        assert!(validate(&single_enc).is_ok());
        let single_graph = build(&single_enc, 77);
        assert_eq!(single_graph["13"]["class_type"], "CLIPLoader");
        assert_eq!(single_graph["13"]["inputs"]["type"], "ace");
        assert_valid_graph_links(&single_graph);

        let mut bad = aio.clone();
        bad.bpm = Some(9);
        assert!(validate(&bad).is_err());
        bad.bpm = Some(301);
        assert!(validate(&bad).is_err());
        bad.bpm = Some(120);
        bad.timesignature = Some("5".into());
        assert!(validate(&bad).is_err());
        bad.timesignature = Some("4".into());
        bad.keyscale = Some("H major".into());
        assert!(validate(&bad).is_err());
        bad.keyscale = Some("C major".into());
        bad.language = Some("xx".into());
        assert!(validate(&bad).is_err());
        bad.language = Some("en".into());
        bad.max_duration = 1001.0;
        assert!(validate(&bad).is_err());
        bad.max_duration = 120.0;
        bad.cover = true;
        assert!(validate(&bad).is_err());
    }

    #[test]
    fn minimax_music_3_builds_graph_and_validates_components() {
        let p = MusicParams {
            engine: ENGINE_MINIMAX_MUSIC_3.into(),
            checkpoint: "minimax_music3_dit_int8_convrot.safetensors".into(),
            style: "lo-fi chillhop, 78 bpm, vinyl crackle".into(),
            lyrics: "[Chorus]\nLate night rain".into(),
            max_duration: 180.0,
            steps: 30,
            text_encoder: Some(
                "minimax_music3_text_encoder_pruned_int8_convrot.safetensors".into(),
            ),
            vae: Some("minimax_music3_dav.safetensors".into()),
            ..Default::default()
        };
        assert!(validate(&p).is_ok());
        let graph = build(&p, 99);
        assert_eq!(graph["1"]["class_type"], "UNETLoader");
        assert_eq!(graph["13"]["class_type"], "CLIPLoader");
        assert_eq!(graph["13"]["inputs"]["type"], "minimax");
        assert_eq!(graph["14"]["class_type"], "VAELoader");
        assert_eq!(graph["3"]["class_type"], "MiniMaxMusic3TextEncode");
        assert_eq!(graph["3"]["inputs"]["caption"], p.style);
        assert_eq!(graph["3"]["inputs"]["lyrics"], p.lyrics);
        assert_eq!(graph["3"]["inputs"]["max_duration"], 180.0);
        assert_eq!(graph["4"]["class_type"], "EmptyMiniMaxMusic3LatentAudio");
        assert_eq!(graph["4"]["inputs"]["seconds"], json!(["3", 1]));
        assert_eq!(graph["5"]["inputs"]["steps"], 30);
        assert_eq!(graph["5"]["inputs"]["cfg"], 1.7);
        assert_eq!(graph["5"]["inputs"]["sampler_name"], "euler");
        assert_eq!(graph["5"]["inputs"]["scheduler"], "simple");
        assert_eq!(graph["6"]["class_type"], "VAEDecodeAudioTiled");
        assert_eq!(graph["6"]["inputs"]["tile_size"], 1536);
        assert_eq!(graph["6"]["inputs"]["overlap"], 64);
        assert_eq!(graph["8"]["inputs"]["filename_prefix"], "audio/mooshie_mm3");
        assert_valid_graph_links(&graph);

        let mut custom_cfg = p.clone();
        custom_cfg.dit_cfg = Some(2.2);
        custom_cfg.lyrics = "".into();
        let cfg_graph = build(&custom_cfg, 1);
        assert_eq!(cfg_graph["5"]["inputs"]["cfg"], 2.2);
        assert_eq!(cfg_graph["3"]["inputs"]["lyrics"], "[Instrumental]");

        let mut missing_te = p.clone();
        missing_te.text_encoder = None;
        assert!(validate(&missing_te).is_err());
        let mut missing_vae = p.clone();
        missing_vae.vae = None;
        assert!(validate(&missing_vae).is_err());
        let mut too_long = p;
        too_long.max_duration = 361.0;
        assert!(validate(&too_long).is_err());
    }
}
