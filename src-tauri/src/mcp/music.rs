//! MCP music jobs: local YuE2, ACE Music V1 Flash, ACE-Step 1.5, and
//! MiniMax Music 3 songs through the same backend the Music page uses.
//!
//! Unlike images, music graphs are built in Rust from a few fields, so there
//! is no setup to reuse. Finished songs are copied out of ComfyUI into
//! `<app data>/music`, so the agent gets a local file even when the worker is
//! remote. They don't appear in the Music page library, which lives in the
//! browser.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::jobs::{JobStatus, Store, Tracked};
use crate::comfyui::types::LoraParam;
use crate::commands::music as music_cmd;
use crate::state::AppState;
use crate::templates::music::{self, MusicParams, MusicSampling, MusicTask};

/// Songs run long: up to several minutes of audio, plus optional planning.
const RUN_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const POLL_INTERVAL: Duration = Duration::from_secs(3);
/// Same limit as the Music page before it reports the song as lost.
const MAX_MISSING_POLLS: u32 = 5;
const MAX_FAILED_POLLS: u32 = 10;
pub const DEFAULT_DURATION: f64 = 120.0;
pub const DEFAULT_STEPS: u32 = 32;
pub const DEFAULT_ACE_MUSIC_FLASH_STEPS: u32 = 15;
pub const DEFAULT_ACE_STEP_15_TURBO_STEPS: u32 = 8;
pub const DEFAULT_ACE_STEP_15_FULL_STEPS: u32 = 50;
pub const DEFAULT_MINIMAX_MUSIC_3_STEPS: u32 = 30;

#[derive(Debug, Default, Deserialize)]
pub struct MusicLoraInput {
    pub name: String,
    #[serde(alias = "strength_model")]
    pub strength: Option<f64>,
    pub strength_clip: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct MusicRequest {
    #[serde(default)]
    pub style: String,
    #[serde(default)]
    pub lyrics: String,
    pub engine: Option<String>,
    pub checkpoint: Option<String>,
    pub text_encoder: Option<String>,
    pub text_encoder_2: Option<String>,
    pub vae: Option<String>,
    pub duration_seconds: Option<f64>,
    pub steps: Option<u32>,
    pub seed: Option<i64>,
    pub planning: Option<String>,
    /// ABC score for the song to follow (YuE2 and ACE Music V1 Flash).
    pub score: Option<String>,
    /// Render ACE Music V1 Flash conditioning/score via YuE2 on the same worker.
    pub render_with_yue2: Option<bool>,
    pub yue2_checkpoint: Option<String>,
    pub bpm: Option<u32>,
    pub timesignature: Option<String>,
    pub language: Option<String>,
    pub keyscale: Option<String>,
    pub generate_audio_codes: Option<bool>,
    pub dit_cfg: Option<f64>,
    #[serde(default)]
    pub loras: Vec<MusicLoraInput>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MusicJob {
    pub job_id: String,
    pub status: JobStatus,
    pub engine: String,
    pub checkpoint: String,
    pub style: String,
    pub seed: String,
    /// The saved FLAC on the MooshieUI machine.
    pub file: Option<String>,
    /// The ABC score YuE2 planned or followed, saved next to the FLAC.
    pub score_file: Option<String>,
    pub generated_seconds: Option<f64>,
    pub error: Option<String>,
    #[serde(skip)]
    pub comfy_prompt_id: Option<String>,
}

impl Tracked for MusicJob {
    fn finished(&self) -> bool {
        self.status.finished()
    }
}

static JOBS: Store<MusicJob> = Store::new();

pub fn is_music_job(job_id: &str) -> bool {
    job_id.starts_with("mcp-music-")
}

pub fn get(job_id: &str) -> Option<watch::Receiver<MusicJob>> {
    JOBS.get(job_id)
}

pub fn active() -> Vec<MusicJob> {
    JOBS.active()
}

pub fn recent(n: usize) -> Vec<MusicJob> {
    JOBS.recent(n)
}

/// Pick an installed file: exact, case-insensitive, file stem, or a unique
/// substring. Default: the first one installed.
fn pick_installed(
    wanted: Option<&str>,
    installed: &[String],
    label: &str,
    empty_msg: &str,
) -> Result<String, String> {
    if installed.is_empty() {
        return Err(empty_msg.into());
    }
    let Some(wanted) = wanted.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(installed[0].clone());
    };
    let lower = wanted.to_lowercase();
    let stem = |s: &str| {
        let s = s.rsplit(['/', '\\']).next().unwrap_or(s);
        s.rsplit_once('.').map_or(s, |(a, _)| a).to_lowercase()
    };
    if let Some(found) = installed.iter().find(|c| *c == wanted) {
        return Ok(found.clone());
    }
    if let Some(found) = installed
        .iter()
        .find(|c| c.to_lowercase() == lower || stem(c) == stem(wanted))
    {
        return Ok(found.clone());
    }
    let partial: Vec<&String> = installed
        .iter()
        .filter(|c| c.to_lowercase().contains(&lower))
        .collect();
    match partial.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!(
            "No {label} matches '{wanted}'. Installed: {}",
            installed.join(", ")
        )),
        many => Err(format!(
            "'{wanted}' matches several {label}s: {}",
            many.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Pick a YuE2 checkpoint: exact, case-insensitive, file stem, or a unique
/// substring. Default: the first one installed.
pub fn pick_checkpoint(wanted: Option<&str>, installed: &[String]) -> Result<String, String> {
    pick_installed(
        wanted,
        installed,
        "YuE2 checkpoint",
        "No YuE2 checkpoint is installed. Download one from MooshieUI's Music page.",
    )
}

/// Turn the agent's request into YuE2 Music page params, with the page's defaults.
pub fn to_params(req: &MusicRequest, installed: &[String]) -> Result<MusicParams, String> {
    let score = req.score.as_deref().unwrap_or("").trim().to_string();
    let planning = match req.planning.as_deref().map(str::trim) {
        None | Some("") => "full".to_string(),
        Some(p) => p.to_lowercase(),
    };
    let params = MusicParams {
        engine: music::ENGINE_YUE2.into(),
        checkpoint: pick_checkpoint(req.checkpoint.as_deref(), installed)?,
        style: req.style.trim().to_string(),
        lyrics: req.lyrics.trim().to_string(),
        planning,
        abc: score,
        cover: false,
        max_duration: req.duration_seconds.unwrap_or(DEFAULT_DURATION),
        steps: req.steps.unwrap_or(DEFAULT_STEPS),
        seed: req.seed.unwrap_or(-1),
        task: MusicTask::Audio,
        sampling: MusicSampling::default(),
        ..Default::default()
    };
    music::validate(&params)?;
    Ok(params)
}

fn pick_preferred(candidates: &[String], keywords: &[&str]) -> Option<String> {
    for kw in keywords {
        if let Some(found) = candidates.iter().find(|c| c.to_lowercase().contains(kw)) {
            return Some(found.clone());
        }
    }
    candidates.first().cloned()
}

fn resolve_engine(
    req: &MusicRequest,
    caps: &music_cmd::MusicCapabilities,
) -> Result<String, String> {
    if let Some(ref engine) = req.engine {
        let norm = engine.trim().to_lowercase();
        if matches!(
            norm.as_str(),
            music::ENGINE_YUE2
                | music::ENGINE_ACE_MUSIC_FLASH
                | music::ENGINE_ACE_STEP_15
                | music::ENGINE_MINIMAX_MUSIC_3
        ) {
            return Ok(norm);
        }
        return Err(format!(
            "Unsupported music engine '{engine}'. Choose yue2, ace_music_flash, ace_step_15, or minimax_music_3."
        ));
    }
    if let Some(ckpt) = req
        .checkpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let lower = ckpt.to_lowercase();
        let in_flash = caps
            .ace_music_flash_checkpoints
            .iter()
            .any(|m| m.to_lowercase().contains(&lower));
        let in_ace = caps
            .ace_step_15_checkpoints
            .iter()
            .chain(caps.ace_step_15_diffusion_models.iter())
            .any(|m| m.to_lowercase().contains(&lower));
        let in_mm = caps
            .minimax_music_3_diffusion_models
            .iter()
            .any(|m| m.to_lowercase().contains(&lower));
        let in_yue = caps
            .checkpoints
            .iter()
            .any(|m| m.to_lowercase().contains(&lower));
        if in_flash && !in_yue && !in_ace && !in_mm {
            return Ok(music::ENGINE_ACE_MUSIC_FLASH.into());
        }
        if in_ace && !in_yue {
            return Ok(music::ENGINE_ACE_STEP_15.into());
        }
        if in_mm && !in_yue {
            return Ok(music::ENGINE_MINIMAX_MUSIC_3.into());
        }
    }
    if caps.missing_nodes.is_empty() && !caps.checkpoints.is_empty() {
        return Ok(music::ENGINE_YUE2.into());
    }
    if caps.ace_music_flash_missing_nodes.is_empty() && !caps.ace_music_flash_checkpoints.is_empty()
    {
        return Ok(music::ENGINE_ACE_MUSIC_FLASH.into());
    }
    if caps.ace_step_15_missing_nodes.is_empty()
        && (!caps.ace_step_15_checkpoints.is_empty()
            || !caps.ace_step_15_diffusion_models.is_empty())
    {
        return Ok(music::ENGINE_ACE_STEP_15.into());
    }
    if caps.minimax_music_3_missing_nodes.is_empty()
        && !caps.minimax_music_3_diffusion_models.is_empty()
    {
        return Ok(music::ENGINE_MINIMAX_MUSIC_3.into());
    }
    Ok(music::ENGINE_YUE2.into())
}

/// Turn the agent's request into `MusicParams` across any installed music engine,
/// auto-picking matching encoders and VAEs when omitted.
pub fn to_params_for_capabilities(
    req: &MusicRequest,
    caps: &music_cmd::MusicCapabilities,
) -> Result<MusicParams, String> {
    let engine = resolve_engine(req, caps)?;
    if req.render_with_yue2 == Some(true) && engine != music::ENGINE_ACE_MUSIC_FLASH {
        return Err("render_with_yue2 is only supported on ace_music_flash.".into());
    }
    let loras: Vec<LoraParam> = req
        .loras
        .iter()
        .filter(|l| !l.name.trim().is_empty())
        .map(|l| {
            let strength = l.strength.unwrap_or(1.0);
            LoraParam {
                name: l.name.trim().to_string(),
                strength_model: strength,
                strength_clip: l.strength_clip.unwrap_or(strength),
            }
        })
        .collect();
    if !loras.is_empty() && engine != music::ENGINE_ACE_STEP_15 {
        return Err("loras are only supported on ace_step_15.".into());
    }
    match engine.as_str() {
        music::ENGINE_YUE2 => {
            if !caps.missing_nodes.is_empty() {
                return Err(format!(
                    "YuE2 nodes are missing from ComfyUI: {}. Update the managed runtime from MooshieUI's Music page.",
                    caps.missing_nodes.join(", ")
                ));
            }
            to_params(req, &caps.checkpoints)
        }
        music::ENGINE_ACE_MUSIC_FLASH => {
            if !caps.ace_music_flash_missing_nodes.is_empty() {
                return Err(format!(
                    "ACE Music V1 Flash nodes are missing from ComfyUI: {}. Update ComfyUI to v0.50.0+.",
                    caps.ace_music_flash_missing_nodes.join(", ")
                ));
            }
            let checkpoint = pick_installed(
                req.checkpoint.as_deref(),
                &caps.ace_music_flash_checkpoints,
                "ACE Music V1 Flash checkpoint",
                "No ACE Music V1 Flash checkpoint is installed. Download one from MooshieUI's Music page.",
            )?;
            let render_with_yue2 = req.render_with_yue2.unwrap_or(false);
            let yue2_checkpoint = if render_with_yue2 {
                if !caps.ace_flash_yue2_bridge_missing_nodes.is_empty() {
                    return Err(format!(
                        "ACE Music Flash to YuE2 bridge nodes are missing from ComfyUI: {}. Update ComfyUI to v0.50.0+.",
                        caps.ace_flash_yue2_bridge_missing_nodes.join(", ")
                    ));
                }
                Some(pick_installed(
                    req.yue2_checkpoint.as_deref(),
                    &caps.checkpoints,
                    "YuE2 renderer checkpoint",
                    "render_with_yue2 requires a YuE2 checkpoint installed on the same worker.",
                )?)
            } else {
                None
            };
            let score = req.score.as_deref().unwrap_or("").trim().to_string();
            let planning = match req.planning.as_deref().map(str::trim) {
                None | Some("") => "full".to_string(),
                Some(p) => p.to_lowercase(),
            };
            let params = MusicParams {
                engine,
                checkpoint,
                style: req.style.trim().to_string(),
                lyrics: req.lyrics.trim().to_string(),
                planning,
                abc: score,
                max_duration: req.duration_seconds.unwrap_or(DEFAULT_DURATION),
                steps: req.steps.unwrap_or(DEFAULT_ACE_MUSIC_FLASH_STEPS),
                seed: req.seed.unwrap_or(-1),
                task: MusicTask::Audio,
                render_with_yue2,
                yue2_checkpoint,
                ..Default::default()
            };
            music::validate(&params)?;
            Ok(params)
        }
        music::ENGINE_ACE_STEP_15 => {
            if !caps.ace_step_15_missing_nodes.is_empty() {
                return Err(format!(
                    "ACE-Step 1.5 nodes are missing from ComfyUI: {}. Update ComfyUI to v0.46.2+.",
                    caps.ace_step_15_missing_nodes.join(", ")
                ));
            }
            let mut all_models = caps.ace_step_15_checkpoints.clone();
            all_models.extend(caps.ace_step_15_diffusion_models.iter().cloned());
            let checkpoint = if req
                .checkpoint
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            {
                pick_installed(
                    req.checkpoint.as_deref(),
                    &all_models,
                    "ACE-Step 1.5 model",
                    "No ACE-Step 1.5 model is installed. Download one from MooshieUI's Music page.",
                )?
            } else if let Some(aio) = caps.ace_step_15_checkpoints.first() {
                aio.clone()
            } else {
                pick_preferred(&caps.ace_step_15_diffusion_models, &["turbo"]).ok_or_else(|| {
                    "No ACE-Step 1.5 model is installed. Download one from MooshieUI's Music page."
                        .to_string()
                })?
            };
            let is_aio = caps.ace_step_15_checkpoints.contains(&checkpoint);
            let (text_encoder, text_encoder_2, vae) = if is_aio {
                (None, None, None)
            } else {
                let te1 = if let Some(wanted) = req
                    .text_encoder
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    pick_installed(
                        Some(wanted),
                        &caps.ace_step_15_text_encoders,
                        "ACE-Step 1.5 text encoder",
                        "No ACE-Step 1.5 text encoders are installed. Download qwen_0.6b_ace15 and qwen_1.7b_ace15 from MooshieUI's Music page.",
                    )?
                } else {
                    pick_preferred(&caps.ace_step_15_text_encoders, &["0.6b"]).ok_or_else(|| {
                        "No ACE-Step 1.5 text encoders are installed. Download qwen_0.6b_ace15 and qwen_1.7b_ace15 from MooshieUI's Music page.".to_string()
                    })?
                };
                let te2 = if let Some(wanted) = req
                    .text_encoder_2
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(pick_installed(
                        Some(wanted),
                        &caps.ace_step_15_text_encoders,
                        "ACE-Step 1.5 second text encoder",
                        "No ACE-Step 1.5 text encoders are installed.",
                    )?)
                } else if req
                    .text_encoder
                    .as_deref()
                    .is_none_or(|s| s.trim().is_empty())
                {
                    let others: Vec<String> = caps
                        .ace_step_15_text_encoders
                        .iter()
                        .filter(|e| *e != &te1)
                        .cloned()
                        .collect();
                    pick_preferred(&others, &["1.7b", "4b"])
                } else {
                    None
                };
                let vae = pick_installed(
                    req.vae.as_deref(),
                    &caps.ace_step_15_vaes,
                    "ACE-Step 1.5 VAE",
                    "No ACE-Step 1.5 VAE is installed. Download ace_1.5_vae.safetensors from MooshieUI's Music page.",
                )?;
                (Some(te1), te2, Some(vae))
            };
            let is_non_turbo = checkpoint.to_lowercase().contains("base")
                || checkpoint.to_lowercase().contains("sft");
            let default_steps = if is_non_turbo {
                DEFAULT_ACE_STEP_15_FULL_STEPS
            } else {
                DEFAULT_ACE_STEP_15_TURBO_STEPS
            };
            if !loras.is_empty() && !caps.ace_step_15_edit_missing_nodes.is_empty() {
                return Err(format!(
                    "ACE-Step 1.5 LoRA nodes are missing from ComfyUI: {}. Update MooshieUI custom nodes and ComfyUI.",
                    caps.ace_step_15_edit_missing_nodes.join(", ")
                ));
            }
            let params = MusicParams {
                engine,
                checkpoint,
                style: req.style.trim().to_string(),
                lyrics: req.lyrics.trim().to_string(),
                max_duration: req.duration_seconds.unwrap_or(DEFAULT_DURATION),
                steps: req.steps.unwrap_or(default_steps),
                seed: req.seed.unwrap_or(-1),
                text_encoder,
                text_encoder_2,
                vae,
                bpm: req.bpm.or(Some(120)),
                timesignature: req
                    .timesignature
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| Some("4".into())),
                language: req
                    .language
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| Some("en".into())),
                keyscale: req
                    .keyscale
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| Some("C major".into())),
                generate_audio_codes: Some(req.generate_audio_codes.unwrap_or(true)),
                dit_cfg: req.dit_cfg,
                loras,
                ..Default::default()
            };
            music::validate(&params)?;
            Ok(params)
        }
        music::ENGINE_MINIMAX_MUSIC_3 => {
            if !caps.minimax_music_3_missing_nodes.is_empty() {
                return Err(format!(
                    "MiniMax Music 3 nodes are missing from ComfyUI: {}. Update ComfyUI to v0.46.2+.",
                    caps.minimax_music_3_missing_nodes.join(", ")
                ));
            }
            let checkpoint = if req
                .checkpoint
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            {
                pick_installed(
                    req.checkpoint.as_deref(),
                    &caps.minimax_music_3_diffusion_models,
                    "MiniMax Music 3 diffusion model",
                    "No MiniMax Music 3 diffusion model is installed. Download one from MooshieUI's Music page.",
                )?
            } else {
                pick_preferred(&caps.minimax_music_3_diffusion_models, &["int8"]).ok_or_else(
                    || {
                        "No MiniMax Music 3 diffusion model is installed. Download one from MooshieUI's Music page."
                            .to_string()
                    },
                )?
            };
            let text_encoder = if req
                .text_encoder
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            {
                pick_installed(
                    req.text_encoder.as_deref(),
                    &caps.minimax_music_3_text_encoders,
                    "MiniMax Music 3 text encoder",
                    "No MiniMax Music 3 text encoder is installed. Download one from MooshieUI's Music page.",
                )?
            } else {
                pick_preferred(&caps.minimax_music_3_text_encoders, &["int8", "pruned"])
                    .ok_or_else(|| {
                        "No MiniMax Music 3 text encoder is installed. Download one from MooshieUI's Music page."
                            .to_string()
                    })?
            };
            let vae = pick_installed(
                req.vae.as_deref(),
                &caps.minimax_music_3_vaes,
                "MiniMax Music 3 VAE",
                "No MiniMax Music 3 VAE is installed. Download minimax_music3_dav.safetensors from MooshieUI's Music page.",
            )?;
            let params = MusicParams {
                engine,
                checkpoint,
                style: req.style.trim().to_string(),
                lyrics: req.lyrics.trim().to_string(),
                max_duration: req.duration_seconds.unwrap_or(DEFAULT_DURATION),
                steps: req.steps.unwrap_or(DEFAULT_MINIMAX_MUSIC_3_STEPS),
                seed: req.seed.unwrap_or(-1),
                text_encoder: Some(text_encoder),
                vae: Some(vae),
                dit_cfg: req.dit_cfg,
                ..Default::default()
            };
            music::validate(&params)?;
            Ok(params)
        }
        _ => unreachable!(),
    }
}

/// Queue a song and return a receiver that tracks it.
pub fn start(state: Arc<AppState>, req: MusicRequest) -> watch::Receiver<MusicJob> {
    let job = MusicJob {
        job_id: format!("mcp-music-{}", uuid::Uuid::new_v4().simple()),
        status: JobStatus::Queued,
        engine: req.engine.clone().unwrap_or_default(),
        checkpoint: req.checkpoint.clone().unwrap_or_default(),
        style: req.style.trim().to_string(),
        seed: String::new(),
        file: None,
        score_file: None,
        generated_seconds: None,
        error: None,
        comfy_prompt_id: None,
    };
    let tx = JOBS.insert(job.job_id.clone(), job);
    let rx = tx.subscribe();
    tokio::spawn(async move {
        if let Err(e) = run(&state, &tx, req).await {
            tx.send_if_modified(|j| {
                if j.status.finished() {
                    return false;
                }
                j.status = JobStatus::Failed;
                j.error = Some(e.clone());
                true
            });
            log::warn!("[mcp] music job {} failed: {e}", tx.borrow().job_id);
        }
    });
    rx
}

/// Cancel a song. Interrupting goes through the shared queue, which also
/// frees the worker, the same way the Music page cancels.
pub async fn cancel(state: &Arc<AppState>, job_id: &str) -> Result<MusicJob, String> {
    let tx = JOBS
        .sender(job_id)
        .ok_or_else(|| format!("No job '{job_id}'"))?;
    let (was, prompt_id) = {
        let job = tx.borrow();
        (job.status, job.comfy_prompt_id.clone())
    };
    if !was.finished() {
        tx.send_modify(|j| {
            j.status = JobStatus::Cancelled;
            j.error = Some("Cancelled".into());
        });
        if let Some(pid) = prompt_id {
            state
                .interrupt_prompt(Some(&pid))
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    let job = tx.borrow().clone();
    Ok(job)
}

fn cancelled(tx: &watch::Sender<MusicJob>) -> bool {
    tx.borrow().status == JobStatus::Cancelled
}

async fn run(
    state: &Arc<AppState>,
    tx: &watch::Sender<MusicJob>,
    req: MusicRequest,
) -> Result<(), String> {
    let caps = music_cmd::capabilities(state)
        .await
        .map_err(|e| format!("Music generation is unavailable: {e}"))?;
    let params = to_params_for_capabilities(&req, &caps)?;
    tx.send_modify(|j| {
        j.engine = params.engine.clone();
        j.checkpoint = params.checkpoint.clone();
    });
    if cancelled(tx) {
        return Ok(());
    }
    let submitted = music_cmd::submit(state, params, None)
        .await
        .map_err(|e| e.to_string())?;
    let prompt_id = submitted["prompt_id"]
        .as_str()
        .ok_or("ComfyUI returned no prompt id")?
        .to_string();
    let worker_id = submitted["worker_id"]
        .as_u64()
        .ok_or("ComfyUI returned no worker id")? as u32;
    let seed = submitted["seed"].as_str().unwrap_or("").to_string();
    tx.send_modify(|j| {
        j.comfy_prompt_id = Some(prompt_id.clone());
        j.seed = seed.clone();
    });
    if cancelled(tx) {
        let _ = state.interrupt_prompt(Some(&prompt_id)).await;
        return Ok(());
    }
    log::info!(
        "[mcp] music job {} running as prompt {prompt_id}",
        tx.borrow().job_id
    );

    let deadline = tokio::time::Instant::now() + RUN_TIMEOUT;
    let (mut missing, mut failed) = (0, 0);
    let done = loop {
        tokio::time::sleep(POLL_INTERVAL).await;
        if cancelled(tx) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            let _ = state.interrupt_prompt(Some(&prompt_id)).await;
            return Err("Timed out waiting for ComfyUI".into());
        }
        let status = match music_cmd::status(state, &prompt_id, worker_id).await {
            Ok(s) => {
                failed = 0;
                s
            }
            Err(e) => {
                failed += 1;
                if failed >= MAX_FAILED_POLLS {
                    return Err(format!("Lost contact with ComfyUI: {e}"));
                }
                continue;
            }
        };
        match status["status"].as_str().unwrap_or("") {
            "completed" => break status,
            "error" => {
                return Err(status["error"]
                    .as_str()
                    .unwrap_or("Music generation failed")
                    .to_string());
            }
            "missing" => {
                missing += 1;
                if missing >= MAX_MISSING_POLLS {
                    return Err("ComfyUI no longer knows this song (was it restarted?)".into());
                }
            }
            s => {
                missing = 0;
                if s == "running" {
                    tx.send_if_modified(|j| {
                        let change = j.status == JobStatus::Queued;
                        if change {
                            j.status = JobStatus::Running;
                        }
                        change
                    });
                }
            }
        }
    };
    if done["filename"].as_str().is_none() {
        return Err("ComfyUI finished without an audio file".into());
    }

    let audio = music_cmd::audio(state, &prompt_id, worker_id)
        .await
        .map_err(|e| e.to_string())?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(audio)
        .map_err(|e| format!("Invalid audio from ComfyUI: {e}"))?;
    let dir = music_dir().ok_or("Cannot find the app data directory")?;
    let abc = done["abc"].as_str().unwrap_or("").trim().to_string();
    let (file, score_file) = save(&dir, &file_stem(&seed), &bytes, &abc)
        .await
        .map_err(|e| format!("Could not save the song: {e}"))?;
    tx.send_modify(|j| {
        j.status = JobStatus::Done;
        j.file = Some(file.to_string_lossy().into_owned());
        j.score_file = score_file.map(|p| p.to_string_lossy().into_owned());
        j.generated_seconds = done["metadata"]["generated_seconds"].as_f64();
    });
    Ok(())
}

pub fn music_dir() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|d| d.join("music"))
}

fn file_stem(seed: &str) -> String {
    let seed: String = seed.chars().filter(char::is_ascii_digit).take(20).collect();
    format!(
        "mcp_{}_{}",
        chrono::Local::now().format("%Y%m%d_%H%M%S"),
        if seed.is_empty() { "0" } else { &seed }
    )
}

async fn save(
    dir: &std::path::Path,
    stem: &str,
    flac: &[u8],
    abc: &str,
) -> std::io::Result<(PathBuf, Option<PathBuf>)> {
    tokio::fs::create_dir_all(dir).await?;
    let mut name = stem.to_string();
    let mut n = 1;
    while tokio::fs::try_exists(dir.join(format!("{name}.flac"))).await? {
        n += 1;
        name = format!("{stem}_{n}");
    }
    let file = dir.join(format!("{name}.flac"));
    tokio::fs::write(&file, flac).await?;
    let score = if abc.is_empty() {
        None
    } else {
        let path = dir.join(format!("{name}.abc"));
        tokio::fs::write(&path, abc).await?;
        Some(path)
    };
    Ok((file, score))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed() -> Vec<String> {
        vec![
            "yue2_base_bf16.safetensors".to_string(),
            "music/YuE2-large.safetensors".to_string(),
        ]
    }

    #[test]
    fn picks_checkpoints_like_the_image_setups() {
        let all = installed();
        assert_eq!(pick_checkpoint(None, &all).unwrap(), all[0]);
        assert_eq!(pick_checkpoint(Some(" "), &all).unwrap(), all[0]);
        assert_eq!(pick_checkpoint(Some("yue2-large"), &all).unwrap(), all[1]);
        assert_eq!(pick_checkpoint(Some("base"), &all).unwrap(), all[0]);
        assert!(pick_checkpoint(Some("yue2"), &all)
            .unwrap_err()
            .contains("several"));
        assert!(pick_checkpoint(Some("ace"), &all)
            .unwrap_err()
            .contains("Installed"));
        assert!(pick_checkpoint(None, &[])
            .unwrap_err()
            .contains("Music page"));
    }

    #[test]
    fn requests_get_music_page_defaults_and_validation() {
        let req = MusicRequest {
            style: " lo-fi hip hop, warm piano ".into(),
            ..Default::default()
        };
        let p = to_params(&req, &installed()).unwrap();
        assert_eq!(p.style, "lo-fi hip hop, warm piano");
        assert_eq!(p.planning, "full");
        assert_eq!(p.max_duration, DEFAULT_DURATION);
        assert_eq!(p.steps, DEFAULT_STEPS);
        assert_eq!(p.seed, -1);
        assert!(!p.cover);
        assert_eq!(p.task, MusicTask::Audio);

        let empty = MusicRequest::default();
        assert!(to_params(&empty, &installed()).is_err());
        let long = MusicRequest {
            style: "x".into(),
            duration_seconds: Some(400.0),
            ..Default::default()
        };
        assert!(to_params(&long, &installed()).is_err());
        let score_without_plan = MusicRequest {
            style: "x".into(),
            planning: Some("off".into()),
            score: Some("X:1\nK:C\nCDEF|".into()),
            ..Default::default()
        };
        assert!(to_params(&score_without_plan, &installed()).is_err());
        let melody = MusicRequest {
            style: "x".into(),
            planning: Some("Melody".into()),
            ..Default::default()
        };
        assert_eq!(to_params(&melody, &installed()).unwrap().planning, "melody");
    }

    #[test]
    fn music_job_ids_are_told_apart() {
        assert!(is_music_job("mcp-music-abc"));
        assert!(!is_music_job("mcp-abc"));
    }

    #[tokio::test]
    async fn saves_never_overwrite_and_write_the_score() {
        let dir = std::env::temp_dir().join(format!("mcp-music-{}", uuid::Uuid::new_v4()));
        let (a, sa) = save(&dir, "song", b"fLaC1", "X:1\nK:C\nC|").await.unwrap();
        let (b, sb) = save(&dir, "song", b"fLaC2", "").await.unwrap();
        assert_ne!(a, b);
        assert!(sa.is_some() && sb.is_none());
        assert_eq!(std::fs::read(&a).unwrap(), b"fLaC1");
        assert_eq!(std::fs::read(&b).unwrap(), b"fLaC2");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn file_stems_keep_only_digits_of_the_seed() {
        assert!(file_stem("12/../3").ends_with("_123"));
        assert!(file_stem("").ends_with("_0"));
    }

    fn full_caps() -> music_cmd::MusicCapabilities {
        let mut info = serde_json::json!({
            "CheckpointLoaderSimple": {"input": {"required": {"ckpt_name": [[
                "yue2_3b_bf16.safetensors",
                "ace_music_v1_flash_int8_convrot.safetensors",
                "ace_step_1.5_turbo_aio.safetensors"
            ], {}]}}},
            "UNETLoader": {"input": {"required": {"unet_name": [[
                "acestep_v1.5_turbo.safetensors",
                "minimax_music3_dit_int8_convrot.safetensors"
            ], {}]}}},
            "CLIPLoader": {"input": {"required": {"clip_name": [[
                "qwen_0.6b_ace15.safetensors",
                "qwen_1.7b_ace15.safetensors",
                "minimax_music3_text_encoder_pruned_int8_convrot.safetensors"
            ], {}]}}},
            "VAELoader": {"input": {"required": {"vae_name": [[
                "ace_1.5_vae.safetensors",
                "minimax_music3_dav.safetensors"
            ], {}]}}}
        });
        for node in music::REQUIRED_NODES
            .iter()
            .chain(music::ACE_MUSIC_FLASH_REQUIRED_NODES.iter())
            .chain(music::ACE_FLASH_YUE2_BRIDGE_NODES.iter())
            .chain(music::ACE_STEP_15_REQUIRED_NODES.iter())
            .chain(music::ACE_STEP_15_EDIT_NODES.iter())
            .chain(music::MINIMAX_MUSIC_3_REQUIRED_NODES.iter())
        {
            if info[*node].is_null() {
                info[*node] = serde_json::json!({});
            }
        }
        music_cmd::capabilities_from_info(&info)
    }

    #[test]
    fn ace_step_15_and_minimax_music_3_auto_pick_assets_and_validate() {
        let caps = full_caps();

        // ACE Music V1 Flash native + YuE2 bridge + checkpoint inference
        let flash = to_params_for_capabilities(
            &MusicRequest {
                engine: Some("ace_music_flash".into()),
                style: "indie folk, acoustic guitar".into(),
                duration_seconds: Some(420.0),
                ..Default::default()
            },
            &caps,
        )
        .unwrap();
        assert_eq!(flash.engine, music::ENGINE_ACE_MUSIC_FLASH);
        assert_eq!(
            flash.checkpoint,
            "ace_music_v1_flash_int8_convrot.safetensors"
        );
        assert_eq!(flash.steps, DEFAULT_ACE_MUSIC_FLASH_STEPS);
        assert!(!flash.render_with_yue2);

        let flash_bridge = to_params_for_capabilities(
            &MusicRequest {
                checkpoint: Some("ace_music_v1_flash".into()),
                style: "orchestral score".into(),
                render_with_yue2: Some(true),
                ..Default::default()
            },
            &caps,
        )
        .unwrap();
        assert_eq!(flash_bridge.engine, music::ENGINE_ACE_MUSIC_FLASH);
        assert!(flash_bridge.render_with_yue2);
        assert_eq!(
            flash_bridge.yue2_checkpoint.as_deref(),
            Some("yue2_3b_bf16.safetensors")
        );

        // Explicit ACE-Step 1.5 AIO auto-pick + LoRAs
        let ace_aio = to_params_for_capabilities(
            &MusicRequest {
                engine: Some("ace_step_15".into()),
                style: "synthpop, 124 bpm".into(),
                bpm: Some(124),
                keyscale: Some("A minor".into()),
                timesignature: Some("4".into()),
                language: Some("en".into()),
                generate_audio_codes: Some(false),
                loras: vec![MusicLoraInput {
                    name: "synth_style.safetensors".into(),
                    strength: Some(0.8),
                    strength_clip: None,
                }],
                ..Default::default()
            },
            &caps,
        )
        .unwrap();
        assert_eq!(ace_aio.engine, music::ENGINE_ACE_STEP_15);
        assert_eq!(ace_aio.checkpoint, "ace_step_1.5_turbo_aio.safetensors");
        assert_eq!(ace_aio.steps, DEFAULT_ACE_STEP_15_TURBO_STEPS);
        assert!(ace_aio.text_encoder.is_none());
        assert_eq!(ace_aio.generate_audio_codes, Some(false));
        assert_eq!(ace_aio.loras.len(), 1);
        assert_eq!(ace_aio.loras[0].name, "synth_style.safetensors");
        assert_eq!(ace_aio.loras[0].strength_model, 0.8);

        // Explicit split ACE-Step 1.5 auto-picks 0.6b + 1.7b encoders + ace_1.5_vae
        let ace_split = to_params_for_capabilities(
            &MusicRequest {
                engine: Some("ace_step_15".into()),
                checkpoint: Some("acestep_v1.5_turbo.safetensors".into()),
                style: "rock".into(),
                ..Default::default()
            },
            &caps,
        )
        .unwrap();
        assert_eq!(
            ace_split.text_encoder.as_deref(),
            Some("qwen_0.6b_ace15.safetensors")
        );
        assert_eq!(
            ace_split.text_encoder_2.as_deref(),
            Some("qwen_1.7b_ace15.safetensors")
        );
        assert_eq!(ace_split.vae.as_deref(), Some("ace_1.5_vae.safetensors"));

        // MiniMax Music 3 auto-picks diffusion model, pruned int8 encoder, and DAV VAE
        let mm = to_params_for_capabilities(
            &MusicRequest {
                engine: Some("minimax_music_3".into()),
                style: "dreamy lo-fi hip hop".into(),
                dit_cfg: Some(2.0),
                ..Default::default()
            },
            &caps,
        )
        .unwrap();
        assert_eq!(mm.engine, music::ENGINE_MINIMAX_MUSIC_3);
        assert_eq!(mm.checkpoint, "minimax_music3_dit_int8_convrot.safetensors");
        assert_eq!(
            mm.text_encoder.as_deref(),
            Some("minimax_music3_text_encoder_pruned_int8_convrot.safetensors")
        );
        assert_eq!(mm.vae.as_deref(), Some("minimax_music3_dav.safetensors"));
        assert_eq!(mm.steps, DEFAULT_MINIMAX_MUSIC_3_STEPS);
        assert_eq!(mm.dit_cfg, Some(2.0));

        // Checkpoint substring infers engine when engine is omitted
        let inferred = to_params_for_capabilities(
            &MusicRequest {
                checkpoint: Some("minimax_music3_dit".into()),
                style: "ambient".into(),
                ..Default::default()
            },
            &caps,
        )
        .unwrap();
        assert_eq!(inferred.engine, music::ENGINE_MINIMAX_MUSIC_3);

        // Unknown engine is rejected
        assert!(to_params_for_capabilities(
            &MusicRequest {
                engine: Some("unknown_engine".into()),
                style: "pop".into(),
                ..Default::default()
            },
            &caps,
        )
        .is_err());
    }
}
