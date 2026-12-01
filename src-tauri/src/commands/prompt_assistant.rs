use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::error::AppError;
use crate::prompt_assistant::grounding::{self, GenMode};
use crate::prompt_assistant::{
    catalog, describe, hardware, oauth, providers, LlmCatalogEntry, LlmHardware, LocalPick,
};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
pub struct LlmStatus {
    pub installed_models: Vec<String>,
    pub active_model: Option<String>,
    pub server_running: bool,
    /// True when an external OpenAI-compatible endpoint is configured — the
    /// assistant is usable even with no local model installed.
    pub external_enabled: bool,
    /// Cached/static vision capability of the active external model (`None` when
    /// external is disabled or not yet probed).
    pub external_vision: Option<bool>,
    /// Installed bundled vision model that `Describe image` will use when needed
    /// (preferring JoyCaption Beta One).
    pub describe_model: Option<String>,
    /// Configured model tier (`auto` | `compact` | `standard` | `full`).
    pub model_tier: String,
    /// Whether opt-in online Danbooru lookup is enabled.
    pub online_rag_enabled: bool,
}

#[derive(Debug, Default, Deserialize)]
pub struct PromptAssistantOpts {
    /// "short" | "medium" | "detailed"
    pub length: Option<String>,
    #[serde(default)]
    pub include_artists: bool,
    /// The change to apply to the prompt. Non-empty turns an Enhance into an
    /// Edit, which may remove or swap what the prompt says.
    #[serde(default)]
    pub instruction: Option<String>,
    /// One optional label per image in `image_data`, in the same order.
    #[serde(default)]
    pub reference_labels: Vec<String>,
    /// Saved characters the request refers to, with their look and memory
    /// notes. Added to the system prompt for external providers only.
    #[serde(default)]
    pub character_notes: Option<String>,
    /// Active user-defined concept recipes appended to the system prompt.
    #[serde(default)]
    pub recipes: Option<String>,
    /// Live prompt currently in the editor, passed as loose context when
    /// "Include current prompt" is unticked in Enhance chat.
    #[serde(default)]
    pub live_prompt: Option<String>,
    /// From the Enhance chat panel: the model may talk back in a `<reply>`
    /// block, which is split off before the prompt is repaired.
    #[serde(default)]
    pub chat: bool,
}

#[derive(Debug, Clone, Serialize)]
struct DownloadProgress {
    filename: String,
    downloaded: u64,
    total: u64,
    done: bool,
}

#[tauri::command]
pub async fn detect_llm_hardware() -> Result<LlmHardware, AppError> {
    tokio::task::spawn_blocking(hardware::detect)
        .await
        .map_err(|e| AppError::LlmError(format!("hardware detect failed: {e}")))
}

#[tauri::command]
pub async fn list_llm_catalog() -> Result<Vec<LlmCatalogEntry>, AppError> {
    Ok(catalog::catalog())
}

#[tauri::command]
pub async fn llm_status(state: State<'_, Arc<AppState>>) -> Result<LlmStatus, AppError> {
    let pa = &state.prompt_assistant;
    let (external_enabled, external_vision, local_model_id, model_tier, online_rag_enabled) = {
        let cfg = state.config.read().await;
        let ext_vision = if cfg.llm_external_enabled {
            crate::prompt_assistant::vision::cached_external_vision_support(
                &cfg.llm_provider,
                &cfg.llm_external_base_url,
                &cfg.llm_external_model,
            )
        } else {
            None
        };
        (
            cfg.llm_external_enabled,
            ext_vision,
            cfg.prompt_assistant_model_id.clone(),
            cfg.llm_model_tier.clone(),
            cfg.llm_online_rag_enabled,
        )
    };
    Ok(LlmStatus {
        installed_models: pa.installed_models(),
        active_model: pa.server.active_model(),
        server_running: pa.server.is_running(),
        external_enabled,
        external_vision,
        describe_model: pa.vision_model(local_model_id.as_deref()),
        model_tier,
        online_rag_enabled,
    })
}

/// Retrieve grounded Danbooru tags, character/series names, and optional cached
/// Danbooru canon traits for prompt enhancement or character editing.
#[tauri::command]
pub async fn lookup_prompt_rag(
    state: State<'_, Arc<AppState>>,
    query: crate::prompt_assistant::rag::RagQuery,
) -> Result<crate::prompt_assistant::rag::RagResult, AppError> {
    let online_enabled = state.config.read().await.llm_online_rag_enabled;
    Ok(crate::prompt_assistant::rag::lookup(&state.http_client, &query, online_enabled).await)
}

#[tauri::command]
pub async fn download_llm_model(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    variant: String,
    select: Option<bool>,
) -> Result<(), AppError> {
    let pa = state.prompt_assistant.clone();
    let app2 = app.clone();
    let progress = move |filename: &str, downloaded: u64, total: u64, done: bool| {
        app2.emit(
            "llm:download_progress",
            DownloadProgress {
                filename: filename.to_string(),
                downloaded,
                total,
                done,
            },
        )
        .ok();
    };
    pa.download_model(&state.http_client, &id, &variant, &progress)
        .await?;
    // Persist selected model id + mark setup done. A captioner never becomes
    // the assistant model, and a download made only to describe images
    // (`select: false`) leaves the owner's pick alone.
    if select.unwrap_or(true) && catalog::entry(&id).is_some_and(|e| e.purpose != "captioner") {
        let mut cfg = state.config.write().await;
        cfg.prompt_assistant_model_id = Some(id.clone());
        cfg.prompt_assistant_setup_done = true;
        if let Err(e) = crate::config::save_config(&cfg) {
            log::warn!(
                "Failed to persist prompt assistant config after model setup: {}",
                e
            );
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn delete_llm_model(state: State<'_, Arc<AppState>>, id: String) -> Result<(), AppError> {
    state.prompt_assistant.delete_model(&id)?;
    let mut cfg = state.config.write().await;
    if cfg.prompt_assistant_model_id.as_deref() == Some(id.as_str())
        || cfg
            .prompt_assistant_model_id
            .as_deref()
            .is_some_and(|m| !state.prompt_assistant.is_model_installed(m))
    {
        let next = state.prompt_assistant.resolve_assistant_model(None);
        cfg.prompt_assistant_setup_done = next.is_some();
        cfg.prompt_assistant_model_id = next;
        if let Err(e) = crate::config::save_config(&cfg) {
            log::warn!(
                "Failed to persist prompt assistant config after model delete: {}",
                e
            );
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn unload_llm(state: State<'_, Arc<AppState>>) -> Result<(), AppError> {
    state.prompt_assistant.server.unload().await;
    Ok(())
}

/// Route one system+user turn to whichever backend is configured: the external
/// provider when it is enabled, otherwise the bundled local llama-server.
///
/// Every caller that just needs an answer goes through here, so a feature built
/// on the external providers keeps working for users who only have a local
/// model installed.
///
/// `images` only reach the external path. The bundled llama-server runs
/// text-only models, so it drops them and answers from the prompt alone rather
/// than failing.
///
/// The work is boxed. Its future (every provider, the fallback chain, the local
/// server start) runs to a few hundred KB, and Tauri builds a command's future
/// on the main thread before handing it to the runtime. Held inline, it pushed
/// `call_external_llm` past the 1 MB main-thread stack on Windows and crashed
/// the app as soon as a chat sent its first message.
// The turn's own fields plus where it may run; a struct would only move the
// same list somewhere else.
#[allow(clippy::too_many_arguments)]
async fn chat_any(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    system: &str,
    history: &[crate::prompt_assistant::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[crate::prompt_assistant::vision::VisionImage],
    pick: LocalPick,
) -> Result<String, AppError> {
    Box::pin(chat_any_inline(
        app, state, system, history, user, max_tokens, images, pick,
    ))
    .await
}

#[allow(clippy::too_many_arguments)]
async fn chat_any_inline(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    system: &str,
    history: &[crate::prompt_assistant::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[crate::prompt_assistant::vision::VisionImage],
    pick: LocalPick,
) -> Result<String, AppError> {
    let history = crate::prompt_assistant::history::sanitize(history);
    // Before reading the key, not after: providers whose sign-in issues an
    // expiring token store it in the same field an API key lives in, so a
    // stale one would be read out and sent as a bearer credential. No-op for
    // every provider that has no OAuth session stored.
    providers::ensure_fresh_token(&state.http_client, &state.config).await;

    let (
        model_id,
        idle_secs,
        ext_enabled,
        provider,
        ext_base,
        ext_key,
        ext_models,
        fallback_local,
        reasoning_effort,
    ) = {
        let cfg = state.config.read().await;
        (
            cfg.prompt_assistant_model_id.clone(),
            cfg.prompt_assistant_idle_timeout_secs,
            cfg.llm_external_enabled,
            cfg.llm_provider.clone(),
            cfg.llm_external_base_url.clone(),
            cfg.llm_api_key(),
            crate::prompt_assistant::server::model_chain(
                &cfg.llm_external_model,
                &cfg.llm_fallback_models,
            ),
            cfg.llm_fallback_local,
            cfg.llm_reasoning_effort.clone(),
        )
    };

    let resolved_model_id = if ext_enabled {
        crate::prompt_assistant::local_llm::wake_local_server(&state.http_client, &ext_base).await;
        app.emit("llm:stage", "generating").ok();
        let answer = crate::prompt_assistant::server::chat_provider_chain(
            &state.http_client,
            &provider,
            &ext_base,
            &ext_key,
            &ext_models,
            system,
            &history,
            user,
            max_tokens,
            images,
            &reasoning_effort,
        )
        .await;
        // Down or busy, and the owner asked for the bundled model to stand in:
        // carry on to the local path below with a model that writes prose
        // (or, for a turn about an image, one that sees).
        match answer {
            Err(e) if fallback_local && e.is_llm_unavailable() => {
                let Some(local) = state.prompt_assistant.stand_in(model_id.as_deref(), pick) else {
                    return Err(e);
                };
                log::warn!("[prompt-assistant] external LLM unavailable ({e}); answering with local model {local}");
                local
            }
            other => return other,
        }
    } else if pick == LocalPick::Vision {
        state
            .prompt_assistant
            .vision_model(model_id.as_deref())
            .ok_or_else(|| AppError::LlmError("prompt_assistant.no_vision_model".into()))?
    } else {
        state
            .prompt_assistant
            .resolve_assistant_model(model_id.as_deref())
            .ok_or_else(|| AppError::LlmError("prompt_assistant.no_model".into()))?
    };

    run_local_chat(
        app,
        state,
        &resolved_model_id,
        idle_secs,
        system,
        &history,
        user,
        max_tokens,
        images,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_local_chat(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    model_id: &str,
    idle_secs: u64,
    system: &str,
    history: &[crate::prompt_assistant::history::ChatMessage],
    user: &str,
    max_tokens: u32,
    images: &[crate::prompt_assistant::vision::VisionImage],
) -> Result<String, AppError> {
    let images = crate::prompt_assistant::images_for(model_id, images);
    let hw = tokio::task::spawn_blocking(hardware::detect)
        .await
        .map_err(|e| AppError::LlmError(e.to_string()))?;

    app.emit("llm:stage", "loading_model").ok();
    let pa = state.prompt_assistant.clone();
    let app2 = app.clone();
    let progress = move |filename: &str, downloaded: u64, total: u64, done: bool| {
        app2.emit(
            "llm:download_progress",
            DownloadProgress {
                filename: filename.to_string(),
                downloaded,
                total,
                done,
            },
        )
        .ok();
    };
    let port = pa
        .ensure_running(
            &state.http_client,
            model_id,
            hw.total_vram_mb,
            idle_secs,
            &progress,
        )
        .await?;

    app.emit("llm:stage", "generating").ok();
    pa.server
        .chat(
            &state.http_client,
            port,
            system,
            history,
            user,
            max_tokens,
            images,
        )
        .await
}

/// Shared core for enhance/compose: guard, ensure server, ground, generate, repair.
// Mirrors the Tauri commands' argument list, which is their IPC contract.
#[allow(clippy::too_many_arguments)]
async fn run_generation(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    input: &str,
    history: &[crate::prompt_assistant::history::ChatMessage],
    family: &str,
    mode: GenMode,
    opts: &PromptAssistantOpts,
    image_data: Option<Vec<String>>,
) -> Result<String, AppError> {
    // No active-generation guard: contention with an in-flight ComfyUI generation
    // is handled by the free-VRAM check in `ensure_running` (it loads the LLM on
    // CPU when the GPU is busy rather than evicting the diffusion model), so there
    // is no need to hard-block enhance/compose while a generation is queued. In
    // server mode `prompt_queue` is shared across users, where blocking meant one
    // person's generation locked the feature for everyone.
    let (model_id, ext_enabled) = {
        let cfg = state.config.read().await;
        (
            cfg.prompt_assistant_model_id.clone(),
            cfg.llm_external_enabled,
        )
    };

    // Resolve the model purpose (drives tag-only grounding). External endpoints are
    // general-purpose chat models, so no local catalog entry / model id is required.
    let resolved_model_id = if ext_enabled {
        model_id
    } else {
        Some(
            state
                .prompt_assistant
                .resolve_assistant_model(model_id.as_deref())
                .ok_or_else(|| AppError::LlmError("prompt_assistant.no_model".into()))?,
        )
    };
    let purpose = if ext_enabled {
        "natural_language".to_string()
    } else {
        resolved_model_id
            .as_deref()
            .and_then(catalog::entry)
            .map(|e| e.purpose)
            .unwrap_or_else(|| "natural_language".to_string())
    };
    let instruction = opts.instruction.as_deref().unwrap_or("").trim();
    let mode = if mode == GenMode::Enhance && !instruction.is_empty() {
        GenMode::Edit
    } else {
        mode
    };
    // Only an external provider or a bundled vision model can see images; a
    // text-only model would be told about pictures it never receives.
    let sees_images = ext_enabled
        || resolved_model_id
            .as_deref()
            .and_then(catalog::entry)
            .is_some_and(|e| e.has_vision());
    let images = if sees_images {
        crate::prompt_assistant::vision::collect_images(state, None, image_data).await
    } else {
        Vec::new()
    };
    let labels = reference_labels(&opts.reference_labels, images.len());

    let style = grounding::prompt_style(&purpose, family);
    let candidates = grounding::candidates_for(style, &format!("{input} {instruction}"));
    let notes = if purpose == "natural_language" {
        let budget = grounding::character_notes_budget(ext_enabled, resolved_model_id.as_deref());
        grounding::character_notes_with_limit(opts.character_notes.as_deref().unwrap_or(""), budget)
    } else {
        String::new()
    };
    let live_block = grounding::live_prompt_block(
        opts.live_prompt.as_deref().unwrap_or(""),
        mode,
        opts.chat,
        &purpose,
    );
    let has_live = !live_block.is_empty();
    let system = grounding::system_prompt(style, mode, &candidates, opts.include_artists)
        + &grounding::reference_rules(images.len())
        + &notes
        + &grounding::recipes_block(opts.recipes.as_deref().unwrap_or(""))
        + &live_block
        + grounding::chat_rules(opts.chat, &purpose);
    let history = crate::prompt_assistant::history::sanitize(
        crate::prompt_assistant::history::for_purpose(&purpose, history),
    );
    let is_chat_nl = opts.chat && purpose == "natural_language";
    let max_tokens = grounding::max_tokens_for_turn(
        mode,
        opts.length.as_deref(),
        is_chat_nl,
        !history.is_empty(),
    ) + grounding::chat_reply_tokens(opts.chat);
    let user = grounding::user_turn(mode, input, instruction, &labels);

    let system = if is_chat_nl {
        crate::prompt_assistant::history::with_chat_session_clause(
            &system,
            &history,
            mode == GenMode::Edit,
            has_live,
        )
    } else {
        crate::prompt_assistant::history::with_session_clause(&system, &history)
    };
    let raw = chat_any(
        app,
        state,
        &system,
        &history,
        &user,
        max_tokens,
        &images,
        LocalPick::Assistant,
    )
    .await?;
    // Enhance is additive: keep every user tag (named characters included) and don't
    // let the model switch a pinned attribute (a 1boy on a 1girl prompt, red hair on a
    // "blue hair" prompt). No-op for Compose and for prose families.
    // With character notes the reply may end in facts to save to memory, and in
    // the chat a `<reply>` block may come first: both are split off before the
    // prompt is finished, and handed back around it.
    Ok(grounding::finish_answer(
        input,
        raw,
        mode,
        style,
        !notes.is_empty(),
        opts.chat && purpose == "natural_language",
    ))
}

/// One label per image actually sent, padded or cut to match. An image that
/// failed to load is dropped by `collect_images`, so the labels can outnumber it.
fn reference_labels(labels: &[String], count: usize) -> Vec<String> {
    (0..count)
        .map(|i| labels.get(i).cloned().unwrap_or_default())
        .collect()
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn enhance_prompt(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    prompt: String,
    family: String,
    opts: Option<PromptAssistantOpts>,
    history: Option<Vec<crate::prompt_assistant::history::ChatMessage>>,
    image_data: Option<Vec<String>>,
    request_id: Option<String>,
) -> Result<String, AppError> {
    let opts = opts.unwrap_or_default();
    let history = history.unwrap_or_default();
    cancellable(
        request_id.as_deref(),
        run_generation(
            &app,
            &state,
            &prompt,
            &history,
            &family,
            GenMode::Enhance,
            &opts,
            image_data,
        ),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn compose_prompt(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    description: String,
    family: String,
    opts: Option<PromptAssistantOpts>,
    history: Option<Vec<crate::prompt_assistant::history::ChatMessage>>,
    image_data: Option<Vec<String>>,
    request_id: Option<String>,
) -> Result<String, AppError> {
    let opts = opts.unwrap_or_default();
    let history = history.unwrap_or_default();
    cancellable(
        request_id.as_deref(),
        run_generation(
            &app,
            &state,
            &description,
            &history,
            &family,
            GenMode::Compose,
            &opts,
            image_data,
        ),
    )
    .await
}

/// Run a prompt assistant command that the client may cancel by `request_id`.
async fn cancellable(
    request_id: Option<&str>,
    work: impl std::future::Future<Output = Result<String, AppError>>,
) -> Result<String, AppError> {
    crate::prompt_assistant::cancel::run(request_id, None, work)
        .await
        .unwrap_or_else(|| {
            Err(AppError::LlmError(
                crate::prompt_assistant::cancel::CANCELLED.into(),
            ))
        })
}

/// Stop the prompt assistant request the client tagged with `request_id`.
///
/// Dropping the request is what frees the backend: the connection to a hosted
/// provider or the bundled llama-server closes, and a companion's child process
/// is killed, so the next request does not queue behind this one.
#[tauri::command]
pub async fn cancel_llm_request(request_id: String) -> Result<(), AppError> {
    crate::prompt_assistant::cancel::cancel(&request_id, None);
    Ok(())
}

/// Read the current external-provider settings without exposing the key.
#[tauri::command]
pub async fn get_llm_provider(
    state: State<'_, Arc<AppState>>,
) -> Result<providers::LlmProviderState, AppError> {
    Ok(providers::read_state(&state.config).await)
}

/// Switch the external LLM provider, prefilling its API root and model.
#[tauri::command]
pub async fn set_llm_provider(
    state: State<'_, Arc<AppState>>,
    provider: String,
) -> Result<providers::LlmProviderState, AppError> {
    providers::select(&state.config, &provider).await
}

/// Store the API key for the current provider. An empty key clears it.
#[tauri::command]
pub async fn set_llm_api_key(
    state: State<'_, Arc<AppState>>,
    api_key: String,
) -> Result<providers::LlmProviderState, AppError> {
    providers::store_key(&state.config, &api_key).await
}

/// Set the model to use with the current provider.
#[tauri::command]
pub async fn set_llm_model(
    state: State<'_, Arc<AppState>>,
    model: String,
) -> Result<providers::LlmProviderState, AppError> {
    providers::set_model(&state.config, &model).await
}

/// Set the models tried, in order, when the configured one cannot answer.
#[tauri::command]
pub async fn set_llm_fallback_models(
    state: State<'_, Arc<AppState>>,
    models: Vec<String>,
) -> Result<providers::LlmProviderState, AppError> {
    providers::set_fallback_models(&state.config, &models).await
}

/// Point a self-hosted provider at its OpenAI-compatible API root.
#[tauri::command]
pub async fn set_llm_base_url(
    state: State<'_, Arc<AppState>>,
    base_url: String,
) -> Result<providers::LlmProviderState, AppError> {
    providers::set_base_url(&state.config, &base_url).await
}

/// Ask the provider which models the stored key can actually use.
#[tauri::command]
pub async fn list_external_llm_models(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<String>, AppError> {
    providers::list_available_models(&state.http_client, &state.config).await
}

/// Sign in to a provider that supports it and store what the flow issues.
///
/// The two supported flows end in different things, which is why they store
/// differently: OpenRouter hands back a durable API key, Nous Portal hands back
/// an expiring access token plus the refresh token and client id needed to
/// renew it.
///
/// Desktop only: the redirect lands on a loopback port owned by this process,
/// which is unreachable from a browser on another machine. Browser mode offers
/// API-key entry instead.
#[tauri::command]
pub async fn connect_llm_oauth(
    state: State<'_, Arc<AppState>>,
    provider: String,
) -> Result<providers::LlmProviderState, AppError> {
    let known = providers::provider(&provider)
        .ok_or_else(|| AppError::LlmError(format!("Unknown LLM provider: {provider}")))?;
    if !known.oauth {
        return Err(AppError::LlmError(format!(
            "{provider} has no sign-in flow; paste an API key instead."
        )));
    }

    match provider.as_str() {
        "chatgpt" | "gemini-cli" => providers::connect_companion(&state, &provider).await,
        "nous" => {
            let session = oauth::connect_nous(&state.http_client).await?;
            providers::store_oauth_session(&state.config, &provider, session).await
        }
        // Desktop is the instance owner; the device code goes to its own
        // connections only.
        "xai-oauth" => providers::connect_xai_session(&state, None).await,
        _ => {
            let key = oauth::connect_openrouter(&state.http_client).await?;
            providers::store_oauth_key(&state.config, &provider, key).await
        }
    }
}

#[tauri::command]
pub async fn cancel_llm_oauth() -> Result<(), AppError> {
    crate::prompt_assistant::companion::cancel_login();
    Ok(())
}

/// Store the xAI OAuth client id (and optional scope override) this install
/// should present when signing in.
///
/// Separate from the sign-in itself because xAI issues client ids by hand and
/// MooshieUI ships none: without this the `xai-oauth` provider has nothing to
/// identify itself with. Neither value is secret, so both round-trip to the UI.
#[tauri::command]
pub async fn set_llm_xai_client(
    state: State<'_, Arc<AppState>>,
    client_id: String,
    scope: String,
) -> Result<providers::LlmProviderState, AppError> {
    providers::set_xai_client(&state.config, &client_id, &scope).await
}

/// Return curated OpenRouter presets from the 24-hour disk cache, remote
/// static manifest, or compiled-in fallback.
#[tauri::command]
pub async fn get_llm_presets(
    state: State<'_, Arc<AppState>>,
    force_refresh: Option<bool>,
) -> Result<crate::prompt_assistant::presets::LlmPresetManifest, AppError> {
    Ok(crate::prompt_assistant::presets::get_manifest(
        &state.http_client,
        force_refresh.unwrap_or(false),
    )
    .await)
}

/// Apply one of the curated OpenRouter presets (`free`, `balanced`, `quality`).
#[tauri::command]
pub async fn apply_openrouter_preset(
    state: State<'_, Arc<AppState>>,
    preset_id: String,
) -> Result<providers::LlmProviderState, AppError> {
    providers::apply_openrouter_preset(&state.http_client, &state.config, &preset_id).await
}

/// Read-only check of the user's OpenRouter key status via `/api/v1/key`.
/// Never returns the API key itself.
#[tauri::command]
pub async fn check_openrouter_key_status(
    state: State<'_, Arc<AppState>>,
) -> Result<crate::prompt_assistant::openrouter::OpenRouterKeyStatus, AppError> {
    crate::prompt_assistant::openrouter::fetch_key_status(&state.http_client, &state.config).await
}

/// Enable or disable the external LLM path directly.
#[tauri::command]
pub async fn set_llm_external_enabled(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<providers::LlmProviderState, AppError> {
    providers::set_enabled(&state.config, enabled).await
}

/// Run one system+user turn through the configured backend and return it raw.
///
/// Deliberately skips the danbooru grounding that `enhance_prompt` applies: the
/// callers here (the H3 rewrite) want prose in a structured format, and the
/// tag-repair pass would mangle it. The system prompt comes from the client
/// because it belongs to the feature asking for the rewrite, not to the
/// assistant; that is no more privileged than `enhance_prompt`, which already
/// spends the same key on client-supplied text, and `max_tokens` is clamped so
/// a bad caller cannot run up an unbounded bill.
///
/// Two ways to attach an image, because the two callers hold them differently.
/// `image_filename` names one already uploaded to ComfyUI's input folder (a
/// video first frame, say): the client passes the name because the bytes are
/// the one thing it does not keep, and routing megabytes of base64 back through
/// IPC to send it straight out again would be pointless. `image_data` carries
/// base64 directly, for the NovelAI prompt enhance, whose users may have no
/// ComfyUI process running to upload to at all.
///
/// Both end up in one ordered list, filename first. Anything that goes wrong
/// while fetching or encoding degrades to a turn without that image, because a
/// rewrite written from the prompt alone beats an error dialog.
// A Tauri command's parameters are its IPC argument names, so bundling them
// into a struct would change the contract every caller uses.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn call_external_llm(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    system: String,
    prompt: String,
    max_tokens: Option<u32>,
    image_filename: Option<String>,
    image_data: Option<Vec<String>>,
    history: Option<Vec<crate::prompt_assistant::history::ChatMessage>>,
    request_id: Option<String>,
    temperature: Option<f64>,
    json: Option<bool>,
    system_cache_prefix: Option<String>,
) -> Result<String, AppError> {
    // Complete score edits need more room than short prompt rewrites. Existing
    // callers keep their requested budgets; the upper bound remains explicit.
    let max_tokens = max_tokens.unwrap_or(1024).clamp(64, 16384);
    let history = history.unwrap_or_default();
    let sampling = crate::prompt_assistant::server::Sampling {
        temperature,
        json: json.unwrap_or(false),
    };
    // Boxed: see `chat_any`. Tauri builds this command's future on the main
    // thread, so an unboxed one this deep overflowed its 1 MB stack on Windows.
    cancellable(
        request_id.as_deref(),
        Box::pin(async {
            let images =
                crate::prompt_assistant::vision::collect_images(&state, image_filename, image_data)
                    .await;
            crate::prompt_assistant::server::with_sampling(
                sampling,
                crate::prompt_assistant::server::with_system_cache_prefix(
                    system_cache_prefix,
                    chat_any(
                        &app,
                        &state,
                        &system,
                        &history,
                        &prompt,
                        max_tokens,
                        &images,
                        LocalPick::Assistant,
                    ),
                ),
            )
            .await
        }),
    )
    .await
}

/// Describe an interrogated image in words, as a natural-language prompt.
///
/// `image_token` comes from the interrogation result, which left the image in
/// `AppState::interrogate_frames`. Routes to an installed bundled vision model
/// (preferring JoyCaption) whenever the external provider is disabled or its
/// active model is text-only, while keeping external vision providers working
/// when configured for vision.
#[tauri::command]
pub async fn describe_image(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    image_token: String,
    length: Option<String>,
) -> Result<String, AppError> {
    let frame = state
        .interrogate_frames
        .get(&image_token)
        .ok_or_else(|| AppError::LlmError("prompt_assistant.describe_expired".into()))?;
    let image = frame.encode().await?;
    let length = describe::Length::parse(length.as_deref());
    let images = [image];
    Box::pin(describe_image_inline(&app, &state, &images, length)).await
}

async fn describe_image_inline(
    app: &AppHandle,
    state: &State<'_, Arc<AppState>>,
    images: &[crate::prompt_assistant::vision::VisionImage],
    length: describe::Length,
) -> Result<String, AppError> {
    use crate::prompt_assistant::vision;

    providers::ensure_fresh_token(&state.http_client, &state.config).await;
    let (
        model_id,
        idle_secs,
        ext_enabled,
        provider,
        ext_base,
        ext_key,
        ext_models,
        fallback_local,
        reasoning_effort,
    ) = {
        let cfg = state.config.read().await;
        (
            cfg.prompt_assistant_model_id.clone(),
            cfg.prompt_assistant_idle_timeout_secs,
            cfg.llm_external_enabled,
            cfg.llm_provider.clone(),
            cfg.llm_external_base_url.clone(),
            cfg.llm_api_key(),
            crate::prompt_assistant::server::model_chain(
                &cfg.llm_external_model,
                &cfg.llm_fallback_models,
            ),
            cfg.llm_fallback_local,
            cfg.llm_reasoning_effort.clone(),
        )
    };

    let local_vision = state.prompt_assistant.vision_model(model_id.as_deref());
    let vision_support = if ext_enabled {
        vision::probe_external_vision_support(
            &state.http_client,
            &provider,
            &ext_base,
            &ext_models[0],
        )
        .await
    } else {
        vision::VisionSupport::Unknown
    };

    let raw = match describe::plan_route(ext_enabled, vision_support, local_vision)? {
        describe::DescribeRoute::Local(local_model) => {
            if ext_enabled {
                log::info!(
                    "[prompt-assistant] external model is text-only; describing image with local model {local_model}"
                );
            }
            run_local_chat(
                app,
                state,
                &local_model,
                idle_secs,
                describe::SYSTEM,
                &[],
                describe::instruction(length),
                length.max_tokens(),
                images,
            )
            .await?
        }
        describe::DescribeRoute::External {
            fallback_local_vision,
        } => {
            crate::prompt_assistant::local_llm::wake_local_server(&state.http_client, &ext_base)
                .await;
            app.emit("llm:stage", "generating").ok();
            let answer = crate::prompt_assistant::server::chat_provider_chain(
                &state.http_client,
                &provider,
                &ext_base,
                &ext_key,
                &ext_models,
                describe::SYSTEM,
                &[],
                describe::instruction(length),
                length.max_tokens(),
                images,
                &reasoning_effort,
            )
            .await;
            match answer {
                Ok(text) if !describe::saw_no_image(&text) => text,
                Ok(_) => {
                    vision::record_external_vision(
                        &ext_base,
                        &ext_models[0],
                        vision::VisionSupport::Unsupported,
                    );
                    if let Some(local_model) = fallback_local_vision {
                        log::info!(
                            "[prompt-assistant] external model reported NO_IMAGE; falling back to local model {local_model}"
                        );
                        run_local_chat(
                            app,
                            state,
                            &local_model,
                            idle_secs,
                            describe::SYSTEM,
                            &[],
                            describe::instruction(length),
                            length.max_tokens(),
                            images,
                        )
                        .await?
                    } else {
                        return Err(AppError::LlmError(
                            "prompt_assistant.provider_no_vision".into(),
                        ));
                    }
                }
                Err(e) if vision::is_vision_rejection(&e) => {
                    vision::record_external_vision(
                        &ext_base,
                        &ext_models[0],
                        vision::VisionSupport::Unsupported,
                    );
                    if let Some(local_model) = fallback_local_vision {
                        log::info!(
                            "[prompt-assistant] external model rejected image ({e}); falling back to local model {local_model}"
                        );
                        run_local_chat(
                            app,
                            state,
                            &local_model,
                            idle_secs,
                            describe::SYSTEM,
                            &[],
                            describe::instruction(length),
                            length.max_tokens(),
                            images,
                        )
                        .await?
                    } else {
                        return Err(AppError::LlmError(
                            "prompt_assistant.provider_no_vision".into(),
                        ));
                    }
                }
                Err(e) if fallback_local && e.is_llm_unavailable() => {
                    if let Some(local_model) = fallback_local_vision {
                        log::warn!(
                            "[prompt-assistant] external LLM unavailable ({e}); describing with local model {local_model}"
                        );
                        run_local_chat(
                            app,
                            state,
                            &local_model,
                            idle_secs,
                            describe::SYSTEM,
                            &[],
                            describe::instruction(length),
                            length.max_tokens(),
                            images,
                        )
                        .await?
                    } else {
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            }
        }
    };

    if describe::saw_no_image(&raw) {
        return Err(AppError::LlmError(
            "prompt_assistant.provider_no_vision".into(),
        ));
    }
    Ok(describe::clean(&raw))
}
