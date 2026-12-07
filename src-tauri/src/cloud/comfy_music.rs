//! Comfy Partner Nodes & Comfy Cloud music generation (`https://api.comfy.org`).
//!
//! Supports `comfy-partner:minimax-music-3` (Comfy Cloud `minimax-music-3/text-to-audio`)
//! and `comfy-partner:sonilo-music-1.5` (`/proxy/sonilo/v1/text-to-music-l`).
//! Converts returned MP3/WAV/OGG audio to FLAC for the Music tab player & exporter.
//!
//! Zero `tauri` imports: compiles cleanly in both `desktop` and `server` builds.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use reqwest::multipart::Form;
use reqwest::Method;
use serde_json::{json, Value};

use crate::cloud::comfy_api;
use crate::cloud::scene::audio;
use crate::error::AppError;
use crate::state::AppState;
use crate::templates::music::MusicParams;

const MAX_POLL_TIME: Duration = Duration::from_secs(12 * 60);
const MAX_AUDIO_BYTES: usize = 192 * 1024 * 1024;
const MAX_COMPLETED_JOBS: usize = 16;

const SONILO_CREATE_PATH: &str = "/proxy/sonilo/v1/text-to-music-l";
const SONILO_TASK_BASE: &str = "/proxy/sonilo/v1/tasks";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComfyMusicModel {
    MinimaxMusic3,
    SoniloMusic15,
}

impl ComfyMusicModel {
    pub fn parse(checkpoint: &str) -> Result<Self, AppError> {
        let stripped = checkpoint
            .trim()
            .strip_prefix("comfy-partner:")
            .unwrap_or(checkpoint.trim())
            .to_ascii_lowercase();
        match stripped.as_str() {
            "minimax-music-3" | "minimax_music_3" => Ok(Self::MinimaxMusic3),
            "sonilo-music-1.5" | "sonilo_music_1_5" => Ok(Self::SoniloMusic15),
            other => Err(AppError::InvalidWorkflow(format!(
                "Unknown Comfy Partner music model: {other}"
            ))),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::MinimaxMusic3 => "comfy-partner:minimax-music-3",
            Self::SoniloMusic15 => "comfy-partner:sonilo-music-1.5",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MinimaxMusic3 => "MiniMax Music 3 [Beta]",
            Self::SoniloMusic15 => "Sonilo Music 1.5",
        }
    }
}

#[derive(Debug, Clone)]
pub enum ComfyMusicJobState {
    Running,
    Completed {
        filename: String,
        flac_bytes: Arc<Vec<u8>>,
        metadata: Value,
    },
    Failed(String),
}

#[derive(Debug, Default)]
pub struct ComfyMusicJobs {
    inner: Mutex<ComfyMusicJobsInner>,
}

#[derive(Debug, Default)]
struct ComfyMusicJobsInner {
    order: Vec<String>,
    map: HashMap<String, ComfyMusicJobState>,
}

impl ComfyMusicJobs {
    pub fn insert_running(&self, prompt_id: &str) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.order.push(prompt_id.to_string());
        inner
            .map
            .insert(prompt_id.to_string(), ComfyMusicJobState::Running);
    }

    pub fn finish(&self, prompt_id: &str, state: ComfyMusicJobState) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let ComfyMusicJobsInner { order, map } = &mut *guard;
        map.insert(prompt_id.to_string(), state);
        let finished_ids: Vec<String> = order
            .iter()
            .filter(|id| !matches!(map.get(*id), Some(ComfyMusicJobState::Running)))
            .cloned()
            .collect();
        if finished_ids.len() > MAX_COMPLETED_JOBS {
            let excess = finished_ids.len() - MAX_COMPLETED_JOBS;
            for old in &finished_ids[..excess] {
                map.remove(old);
            }
            order.retain(|id| map.contains_key(id));
        }
    }

    pub fn get(&self, prompt_id: &str) -> Option<ComfyMusicJobState> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.map.get(prompt_id).cloned()
    }
}

fn validate_and_build_minimax_body(params: &MusicParams, seed: u32) -> Result<Value, AppError> {
    let style = params.style.trim();
    if style.is_empty() {
        return Err(AppError::InvalidWorkflow(
            "Enter a music style prompt before generating.".into(),
        ));
    }
    let duration = if params.max_duration.is_finite() {
        params.max_duration.clamp(10.0, 240.0)
    } else {
        120.0
    };
    Ok(json!({
        "workflow": "minimax-music-3/text-to-audio",
        "inputs": {
            "prompt": style,
            "lyrics": params.lyrics.trim(),
            "seed": seed,
            "max_duration": duration,
            "caption_cfg": 1.5,
            "audio_quality": "V0",
        }
    }))
}

fn build_sonilo_prompt(params: &MusicParams) -> Result<(String, Option<u32>), AppError> {
    let style = params.style.trim();
    let lyrics = params.lyrics.trim();
    if style.is_empty() && lyrics.is_empty() {
        return Err(AppError::InvalidWorkflow(
            "Enter a music prompt before generating.".into(),
        ));
    }
    let combined = if !style.is_empty() && !lyrics.is_empty() {
        format!("{style}\n\n{lyrics}")
    } else if !style.is_empty() {
        style.to_string()
    } else {
        lyrics.to_string()
    };
    let trimmed: String = combined.chars().take(2000).collect();
    let dur = if params.max_duration.is_finite() && params.max_duration >= 1.0 {
        Some((params.max_duration.round() as u32).clamp(10, 360))
    } else {
        None
    };
    Ok((trimmed, dur))
}

async fn transcode_to_flac(state: &AppState, raw_bytes: Vec<u8>) -> Result<Vec<u8>, AppError> {
    if raw_bytes.starts_with(b"fLaC") {
        return Ok(raw_bytes);
    }
    let ffmpeg = state.media_tools.path("ffmpeg").ok_or_else(|| {
        AppError::Other(
            "ffmpeg is required to play Comfy Partner music tracks. Install or update ffmpeg in Settings.".into(),
        )
    })?;
    let dir: PathBuf = std::env::temp_dir().join(format!("mooshie-music-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir_all(&dir).await?;
    let raw_path = dir.join("input.audio");
    let flac_path = dir.join("output.flac");

    let res: Result<Vec<u8>, AppError> = async {
        tokio::fs::write(&raw_path, &raw_bytes).await?;
        audio::run_ffmpeg(
            &ffmpeg,
            &[
                "-hide_banner".into(),
                "-y".into(),
                "-i".into(),
                raw_path.to_string_lossy().into_owned(),
                "-c:a".into(),
                "flac".into(),
                flac_path.to_string_lossy().into_owned(),
            ],
            false,
        )
        .await?;
        let out = tokio::fs::read(&flac_path).await?;
        if !out.starts_with(b"fLaC") {
            return Err(AppError::Other(
                "Converted audio track is not a valid FLAC file.".into(),
            ));
        }
        Ok(out)
    }
    .await;

    let _ = tokio::fs::remove_dir_all(&dir).await;
    res
}

async fn run_job(
    state: Arc<AppState>,
    prompt_id: String,
    api_key: String,
    model: ComfyMusicModel,
    params: MusicParams,
    seed: u32,
) -> Result<(Vec<u8>, Value), AppError> {
    let (url, attach_auth) = match model {
        ComfyMusicModel::MinimaxMusic3 => {
            let body = validate_and_build_minimax_body(&params, seed)?;
            let hint = if params.max_duration.is_finite() {
                (params.max_duration.round().max(30.0) as u32).min(360)
            } else {
                120
            };
            comfy_api::submit_and_poll_comfy_cloud(
                &state,
                None,
                &prompt_id,
                &api_key,
                &body,
                Duration::from_secs(4),
                MAX_POLL_TIME,
                hint,
                "audio",
            )
            .await?
        }
        ComfyMusicModel::SoniloMusic15 => {
            let (prompt_text, dur) = build_sonilo_prompt(&params)?;
            let mut form = Form::new().text("prompt", prompt_text);
            if let Some(d) = dur {
                form = form.text("duration", d.to_string());
            }
            let created = comfy_api::api_multipart_request(
                &state.http_client,
                SONILO_CREATE_PATH,
                &api_key,
                form,
                comfy_api::SUBMIT_TIMEOUT,
                comfy_api::MAX_JSON_BYTES,
            )
            .await?;
            let task_id = created["task_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::Other("Sonilo Music 1.5 did not return task_id.".into())
                })?;
            let poll_path = format!("{SONILO_TASK_BASE}/{task_id}");
            let started = Instant::now();
            let mut consecutive_errors = 0u32;
            let raw_url = loop {
                if comfy_api::sleep_or_cancelled(&state, &prompt_id, Duration::from_secs(4)).await {
                    return Err(AppError::Other("Music generation cancelled.".into()));
                }
                if started.elapsed() > MAX_POLL_TIME {
                    return Err(AppError::Other(
                        "Sonilo Music 1.5 timed out waiting for completion.".into(),
                    ));
                }
                match comfy_api::api_json_request(
                    &state.http_client,
                    Method::GET,
                    &poll_path,
                    &api_key,
                    None,
                    comfy_api::POLL_TIMEOUT,
                )
                .await
                {
                    Ok(v) => {
                        consecutive_errors = 0;
                        let status = v["status"].as_str().unwrap_or("").to_ascii_lowercase();
                        match status.as_str() {
                            "succeeded" => {
                                break v["audio"]["url"]
                                    .as_str()
                                    .ok_or_else(|| {
                                        AppError::Other(
                                            "Sonilo Music 1.5 completed without an audio URL."
                                                .into(),
                                        )
                                    })?
                                    .to_string();
                            }
                            "failed" | "error" | "cancelled" | "canceled" => {
                                let msg = v["error"]
                                    .as_str()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("Sonilo Music 1.5 generation failed.");
                                return Err(AppError::Other(msg.to_string()));
                            }
                            _ => {}
                        }
                    }
                    Err(e) => {
                        if matches!(&e, AppError::LlmError(_)) {
                            return Err(e);
                        }
                        consecutive_errors += 1;
                        if consecutive_errors >= comfy_api::MAX_POLL_ERRORS {
                            return Err(e);
                        }
                    }
                }
            };
            comfy_api::validate_https_cdn_url(&raw_url, "audio")?
        }
    };

    if state.prompt_queue.is_cancelled(&prompt_id) {
        return Err(AppError::Other("Music generation cancelled.".into()));
    }

    let raw_bytes = comfy_api::download_bytes(
        &state.http_client,
        &url,
        attach_auth,
        &api_key,
        comfy_api::DOWNLOAD_TIMEOUT,
        MAX_AUDIO_BYTES,
        "audio",
    )
    .await?;
    let flac = transcode_to_flac(&state, raw_bytes).await?;
    let meta = json!({
        "abc_truncated": false,
        "semantic_truncated": false,
        "score_source": model.id(),
        "generated_seconds": params.max_duration,
    });
    Ok((flac, meta))
}

pub async fn submit(
    state: &Arc<AppState>,
    params: MusicParams,
    owner: Option<String>,
) -> Result<Value, AppError> {
    let model = ComfyMusicModel::parse(&params.checkpoint)?;
    match model {
        ComfyMusicModel::MinimaxMusic3 => {
            let _ = validate_and_build_minimax_body(&params, 42)?;
        }
        ComfyMusicModel::SoniloMusic15 => {
            let _ = build_sonilo_prompt(&params)?;
        }
    }

    let api_key = crate::cloud::resolve_comfy_api_key(state, owner.as_deref())
        .await
        .ok_or_else(|| {
            AppError::Other(
                "No Comfy Credits API key configured. Add your Comfy API key in Settings > Cloud voice and video."
                    .into(),
            )
        })?;

    let seed: u32 = if params.seed < 0 {
        rand::random::<u32>()
    } else {
        u32::try_from(params.seed.rem_euclid(i64::from(u32::MAX) + 1)).unwrap_or(42)
    };
    let prompt_id = format!("comfy-music-{}", uuid::Uuid::new_v4());

    state.comfy_music_jobs.insert_running(&prompt_id);
    state.prompt_queue.mark_music(&prompt_id);
    state.prompt_queue.insert(&prompt_id, owner);
    state.broadcast_queue_positions();

    let bg_state = Arc::clone(state);
    let bg_id = prompt_id.clone();
    tokio::spawn(async move {
        let res = run_job(
            Arc::clone(&bg_state),
            bg_id.clone(),
            api_key,
            model,
            params,
            seed,
        )
        .await;
        match res {
            Ok((flac, metadata)) => {
                let filename = format!("mooshie_comfy_{bg_id}.flac");
                bg_state.comfy_music_jobs.finish(
                    &bg_id,
                    ComfyMusicJobState::Completed {
                        filename,
                        flac_bytes: Arc::new(flac),
                        metadata,
                    },
                );
            }
            Err(err) => {
                log::error!("[comfy-partner-music] job {bg_id} failed: {err}");
                bg_state
                    .comfy_music_jobs
                    .finish(&bg_id, ComfyMusicJobState::Failed(err.to_string()));
            }
        }
        let _ = bg_state.prompt_queue.finish(&bg_id);
        bg_state.broadcast_queue_positions();
    });

    Ok(json!({
        "prompt_id": prompt_id,
        "worker_id": 0,
        "seed": seed.to_string(),
        "kind": "audio",
        "backend": "comfy-partner",
    }))
}

pub fn status(state: &AppState, prompt_id: &str) -> Value {
    match state.comfy_music_jobs.get(prompt_id) {
        Some(ComfyMusicJobState::Running) => json!({ "status": "running" }),
        Some(ComfyMusicJobState::Completed {
            filename, metadata, ..
        }) => json!({
            "status": "completed",
            "kind": "audio",
            "filename": filename,
            "abc": "",
            "metadata": metadata,
        }),
        Some(ComfyMusicJobState::Failed(err)) => json!({ "status": "error", "error": err }),
        None => json!({ "status": "missing" }),
    }
}

pub fn audio(state: &AppState, prompt_id: &str) -> Result<String, AppError> {
    match state.comfy_music_jobs.get(prompt_id) {
        Some(ComfyMusicJobState::Completed { flac_bytes, .. }) => Ok(STANDARD.encode(&*flac_bytes)),
        Some(ComfyMusicJobState::Failed(err)) => Err(AppError::Other(err)),
        _ => Err(AppError::Other(
            "The Comfy Partner audio track is not available yet.".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn music_params(checkpoint: &str) -> MusicParams {
        use crate::templates::music::{MusicSampling, MusicTask};
        MusicParams {
            checkpoint: checkpoint.into(),
            style: "upbeat indie city pop with shimmering synths".into(),
            lyrics: "[Verse]\nNeon rain on the avenue".into(),
            planning: "full".into(),
            abc: String::new(),
            cover: false,
            max_duration: 90.0,
            steps: 32,
            seed: -1,
            task: MusicTask::Audio,
            sampling: MusicSampling::default(),
            ..Default::default()
        }
    }

    #[test]
    fn parses_music_models_and_builds_valid_payloads() {
        assert_eq!(
            ComfyMusicModel::parse("comfy-partner:minimax-music-3").unwrap(),
            ComfyMusicModel::MinimaxMusic3
        );
        assert_eq!(
            ComfyMusicModel::parse("comfy-partner:sonilo-music-1.5").unwrap(),
            ComfyMusicModel::SoniloMusic15
        );
        assert!(ComfyMusicModel::parse("comfy-partner:unknown").is_err());

        let mm = validate_and_build_minimax_body(&music_params("comfy-partner:minimax-music-3"), 7)
            .unwrap();
        assert_eq!(mm["workflow"], "minimax-music-3/text-to-audio");
        assert_eq!(mm["inputs"]["caption_cfg"], 1.5);
        assert_eq!(mm["inputs"]["audio_quality"], "V0");

        let (sonilo_prompt, sonilo_dur) =
            build_sonilo_prompt(&music_params("comfy-partner:sonilo-music-1.5")).unwrap();
        assert!(sonilo_prompt.contains("Neon rain"));
        assert_eq!(sonilo_dur, Some(90));
    }

    #[test]
    fn job_store_evicts_oldest_completed_entries() {
        let jobs = ComfyMusicJobs::default();
        for i in 0..20 {
            let id = format!("comfy-music-{i}");
            jobs.insert_running(&id);
            jobs.finish(
                &id,
                ComfyMusicJobState::Completed {
                    filename: format!("{id}.flac"),
                    flac_bytes: Arc::new(b"fLaC".to_vec()),
                    metadata: json!({}),
                },
            );
        }
        assert!(jobs.get("comfy-music-0").is_none());
        assert!(jobs.get("comfy-music-19").is_some());
    }
}
