//! NovelAI as a second generation backend.
//!
//! NovelAI generations reuse the ComfyUI event contract rather than inventing a
//! parallel one: a synthetic `nai-{uuid}` prompt id is emitted through the same
//! `comfyui:progress` / `comfyui:preview` / `comfyui:output_image` /
//! `comfyui:executing` / `comfyui:execution_error` events, so `App.svelte` and
//! the progress store need no NovelAI-specific handling.

pub mod alpha;
pub mod augment;
pub mod char_pr;
pub mod char_pr_pass;
pub mod client;
pub mod detect;
pub mod enhance;
pub mod face_detail;
pub mod face_pass;
pub mod gate;
pub mod infill;
mod local_refine;
pub mod metadata;
pub mod models;
pub mod params;
pub mod payload;
pub mod presets;
pub mod prompt_syntax;
pub mod reference_canvas;
pub mod response;
pub mod stitch_pr;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(feature = "desktop")]
use tauri::{AppHandle, Emitter};

use base64::Engine as _;
use sha2::{Digest, Sha256};

use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::state::AppState;

pub use client::NovelAiClient;
pub use models::is_novelai_model;
pub use response::{StreamEvent, Subscription};

/// A resolved NovelAI API key, tied to whoever is paying for the request.
///
/// A newtype rather than a bare `String` for two reasons. It makes "whose key
/// is this" a compile-time question at every call site, and its `Debug` is
/// redacted, so the token cannot reach the ring-buffer log through a `{:?}` on
/// some enclosing struct. The log buffer ships to users in diagnostic exports.
///
/// Never put this inside `GenerationParams` or `PreparedAugment`: both are
/// serialised, logged, and written into image metadata.
#[derive(Clone)]
pub struct NaiCredential(String);

impl NaiCredential {
    pub fn new(key: String) -> Self {
        Self(key)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for NaiCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NaiCredential(***)")
    }
}

/// Resolve whose NovelAI key pays for this request, skipping key lookup when
/// the requested action stays entirely on the local ComfyUI backend.
pub async fn resolve_credential_for_params(
    state: &Arc<AppState>,
    username: Option<&str>,
    params: &GenerationParams,
) -> Result<NaiCredential, AppError> {
    if !requires_api_key(params) {
        return Ok(NaiCredential::new(String::new()));
    }
    resolve_credential(state, username).await
}

/// Resolve whose NovelAI key pays for this request.
///
/// `None` means the desktop app, a localhost caller, or an admin account:
/// `webserver::resolve_username` collapses all three to `None`, and they share
/// the instance owner's key in `config`, exactly as before per-account keys
/// existed.
///
/// `Some(user)` is a named account on a hosted server. It uses its own key or
/// it does not generate: falling back to the host's key would put several
/// humans on one NovelAI subscription, which its terms of service forbid, and
/// would bill the host for a guest's work.
///
/// Call this at the request edge, before a prompt id is minted, so a missing
/// key fails the caller's own call instead of arriving later as an
/// `execution_error` against an id the frontend has already committed to.
pub async fn resolve_credential(
    state: &Arc<AppState>,
    username: Option<&str>,
) -> Result<NaiCredential, AppError> {
    let host_key = if username.is_none() {
        let config = state.config.read().await;
        let key = config.novelai_key();
        if key.is_none() {
            if let Some(message) =
                crate::key_source::missing_message(config.novelai_api_key.as_deref(), "NovelAI")
            {
                return Err(AppError::Other(message));
            }
        }
        key
    } else {
        None
    };
    select_credential(host_key, username, crate::user_secrets::load_nai_key)
}

/// Keep account selection testable without touching the live secret store.
fn select_credential(
    host_key: Option<String>,
    username: Option<&str>,
    load_user_key: impl FnOnce(&str) -> Option<String>,
) -> Result<NaiCredential, AppError> {
    match username {
        None => host_key
            .filter(|key| !key.trim().is_empty())
            .map(NaiCredential::new)
            .ok_or_else(|| {
                AppError::Other("No NovelAI API key configured. Add one in Settings.".into())
            }),
        Some(user) => load_user_key(user)
            .filter(|key| !key.trim().is_empty())
            .map(NaiCredential::new)
            .ok_or_else(|| {
                AppError::Other(
                    "No NovelAI API key on this account. Add your own key in Settings.".to_string(),
                )
            }),
    }
}

/// Mint the synthetic prompt id a NovelAI generation reports under.
pub fn new_prompt_id() -> String {
    format!("nai-{}", uuid::Uuid::new_v4())
}

/// NovelAI's largest accepted seed. Seeds are a uint32 in its API, so the
/// app's 63-bit seed space has to be folded down rather than passed through.
pub const MAX_SEED: i64 = u32::MAX as i64;

/// Resolve the app's seed convention (negative means "randomise") into a value
/// NovelAI will accept.
///
/// Folding rather than clamping: a clamp would make every seed above the u32
/// ceiling collapse onto the same image, which silently breaks "same seed, same
/// picture" for anyone who pasted a ComfyUI seed in.
pub fn resolve_seed(seed: i64) -> i64 {
    if seed < 0 {
        (rand::random::<u32>()) as i64
    } else {
        seed % (MAX_SEED + 1)
    }
}

/// Emits generation events to whichever transports this build has.
///
/// Desktop emits to the Tauri window *and* the SSE bus (the desktop binary can
/// also be serving browser clients); the server build has only the bus.
pub struct EventSink {
    state: Arc<AppState>,
    #[cfg(feature = "desktop")]
    app: Option<AppHandle>,
}

impl EventSink {
    pub fn new(state: Arc<AppState>, #[cfg(feature = "desktop")] app: Option<AppHandle>) -> Self {
        Self {
            state,
            #[cfg(feature = "desktop")]
            app,
        }
    }

    pub fn emit(&self, event: &str, payload: serde_json::Value) {
        #[cfg(feature = "desktop")]
        if let Some(app) = &self.app {
            let _ = app.emit(event, payload.clone());
        }
        if let Some(prompt_id) = payload.get("prompt_id").and_then(|v| v.as_str()) {
            crate::comfyui::websocket::cache_temp_event(&self.state, event, prompt_id, &payload);
        }
        self.state.broadcast(event, payload);
    }
}

/// Tell the frontend that the local upscale/refine pass did not run.
///
/// The NovelAI image is already paid for, so every local-pass problem falls
/// back to delivering it untouched. Without a notice that is indistinguishable
/// from the pass having worked, which is how a missing upscale model went
/// unnoticed. `reason` is a locale-key suffix, not a sentence.
fn notify_local_pass(sink: &EventSink, prompt_id: &str, status: &str, reason: &str) {
    sink.emit(
        "novelai:local_pass",
        serde_json::json!({
            "prompt_id": prompt_id,
            "status": status,
            "reason": reason,
        }),
    );
}

fn notify_enhance_pass(sink: &EventSink, prompt_id: &str, status: &str, reason: &str) {
    sink.emit(
        "novelai:enhance_pass",
        serde_json::json!({
            "prompt_id": prompt_id,
            "status": status,
            "reason": reason,
        }),
    );
}

fn emit_post_process_info(
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
    local_refined: bool,
    face_detailed: bool,
    nai_enhanced: bool,
) {
    if !local_refined && !face_detailed && !nai_enhanced {
        return;
    }
    let nai = params.novelai.as_ref();
    let needs_ckpt = crate::templates::upscale_standalone::needs_local_checkpoint(params);
    sink.emit(
        "novelai:post_process_info",
        serde_json::json!({
            "prompt_id": prompt_id,
            "local_refined": local_refined,
            "face_detailed": face_detailed,
            "nai_enhanced": nai_enhanced,
            "upscale_enabled": local_refined && params.upscale_enabled,
            "upscale_method": params.upscale_method,
            "upscale_model": params.upscale_model,
            "upscale_scale": params.upscale_scale,
            "upscale_denoise": params.upscale_denoise,
            "local_checkpoint": if local_refined && needs_ckpt {
                nai.and_then(|n| n.local_checkpoint.clone())
            } else {
                None
            },
            "local_loras": if local_refined && needs_ckpt {
                nai.map(|n| n.local_loras.clone()).unwrap_or_default()
            } else {
                Vec::new()
            },
            "face_engine": if face_detailed {
                Some("novelai")
            } else if local_refined && nai.is_some_and(|n| n.face_detail.uses_local_engine()) {
                Some("local")
            } else {
                None
            },
            "pass_order": nai.map(|n| n.local_pass_order.as_str()).unwrap_or("refine_then_faces"),
        }),
    );
}

/// Tell the frontend that the chained NovelAI 2x outpaint upscale fell back
/// to delivering the already-paid outpainted image untouched.
fn notify_outpaint_upscale(sink: &EventSink, prompt_id: &str, status: &str, reason: &str) {
    sink.emit(
        "novelai:outpaint_upscale",
        serde_json::json!({
            "prompt_id": prompt_id,
            "status": status,
            "reason": reason,
        }),
    );
}

/// Classify a local-pass error for [`notify_local_pass`].
///
/// ComfyUI rejects a graph that names a file its loaders do not list with
/// `value_not_in_list`, which is the common case: an upscale model or local
/// model picked once and since moved or deleted.
fn local_pass_failure_reason(err: &AppError) -> &'static str {
    if err.to_string().contains("value_not_in_list") {
        "missing_model"
    } else {
        "run_failed"
    }
}

/// True when the NovelAI face pass is on, which repaints faces with more
/// NovelAI requests after the base image (and after any local pass).
fn novelai_face_pass_requested(params: &GenerationParams) -> bool {
    params
        .novelai
        .as_ref()
        .is_some_and(|nai| nai.face_detail.enabled && nai.face_detail.uses_novelai_engine())
}

/// Pick the model a request runs against.
///
/// The checkpoint field is the backend switch, but a client may also name
/// the model in the NovelAI block. The checkpoint wins.
fn resolve_model_id(params: &GenerationParams, nai: &params::NovelAiParams) -> String {
    if models::is_novelai_model(&params.checkpoint) {
        params.checkpoint.clone()
    } else {
        nai.model.clone()
    }
}

/// True when this generation asked for, and can get, a transparent background.
///
/// Mirrors the condition `payload::with_transparency` injects the tag under, so
/// the two never disagree about whether the returned PNG carries alpha.
fn transparency_requested(params: &GenerationParams) -> bool {
    params.novelai.as_ref().is_some_and(|nai| {
        if !nai.transparent_background {
            return false;
        }
        let has_input = params
            .input_image
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_mask = params
            .mask_image
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let effective_action = if matches!(params.mode.as_str(), "inpainting" | "outpainting")
            || (nai.action == "infill" && has_input && has_mask)
        {
            "infill"
        } else {
            nai.action.as_str()
        };
        models::find(&resolve_model_id(params, nai))
            .is_some_and(|m| models::effective_for_action(m, effective_action).alpha)
    })
}

/// Vibe encodings already paid for during this run of the app.
///
/// `/ai/encode-vibe` bills 2 Anlas every time it is handed an image it has
/// not seen, so re-running the same generation must not pay again. The key
/// covers everything the token depends on: the image, how much of it NovelAI
/// is asked to extract, and the model the token is minted for.
static VIBE_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

/// Encodings are a few kilobytes each; this bounds the cache without
/// bothering with eviction order, since a cold key only costs one encode.
const VIBE_CACHE_LIMIT: usize = 64;

fn vibe_cache_key(image: &str, information_extracted: f64, model_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(image.as_bytes());
    format!(
        "{model_id}:{information_extracted:.4}:{:x}",
        hasher.finalize()
    )
}

/// Whether a vibe still owes NovelAI an encode.
///
/// A token is minted for one model at one extraction level, so it stops
/// being usable the moment either changes. A vibe that arrived as a bare
/// token with no image cannot be re-encoded here at all, and is left alone.
fn vibe_needs_encoding(vibe: &params::NovelAiVibe, model_id: &str) -> bool {
    if vibe.image.as_deref().unwrap_or_default().is_empty() {
        return false;
    }
    if vibe.encoding.as_deref().unwrap_or_default().is_empty() {
        return true;
    }
    if vibe.encoded_model.as_deref() != Some(model_id) {
        return true;
    }
    // A token minted before the client tracked these fields has no recorded
    // extraction level, so it is treated as stale and paid for once more.
    vibe.encoded_information_extracted
        .is_none_or(|level| (level - vibe.information_extracted).abs() > f64::EPSILON)
}

/// Turn every reference image whose `.naiv4vibe` token is missing or stale
/// into a fresh one.
///
/// V4 and later do not accept a raw image in `reference_image_multiple`:
/// that is the V3 shape, and sending it earns a bare 500 with no hint of
/// what went wrong. The image has to go through `/ai/encode-vibe` first, so
/// this pass runs before the payload is built.
///
/// Returns `None` when there was nothing to encode, so the caller can keep
/// using the params it already has instead of a clone.
async fn encode_pending_vibes(
    client: &NovelAiClient<'_>,
    params: &GenerationParams,
) -> Result<Option<GenerationParams>, AppError> {
    let Some(nai) = params.novelai.as_ref() else {
        return Ok(None);
    };
    let model_id = resolve_model_id(params, nai);
    // An unknown model is `build_request`'s error to report, with a better
    // message than anything this pass could give.
    if !models::find(&model_id).is_some_and(|model| model.vibe_transfer) {
        return Ok(None);
    }
    let pending: Vec<usize> = nai
        .vibes
        .iter()
        .enumerate()
        .filter(|(_, vibe)| vibe_needs_encoding(vibe, &model_id))
        .map(|(index, _)| index)
        .collect();
    if pending.is_empty() {
        return Ok(None);
    }

    let mut encoded = params.clone();
    let nai = encoded
        .novelai
        .as_mut()
        .expect("novelai block present, checked above");
    for index in pending {
        let image = nai.vibes[index].image.clone().unwrap_or_default();
        let extracted = nai.vibes[index].information_extracted;
        let key = vibe_cache_key(&image, extracted, &model_id);
        let encoding = match vibe_cache_get(&key) {
            Some(hit) => hit,
            None => {
                let fresh = client.encode_vibe(&image, &model_id, extracted).await?;
                vibe_cache_put(key, fresh.clone());
                fresh
            }
        };
        nai.vibes[index].encoding = Some(encoding);
        nai.vibes[index].encoded_model = Some(model_id.clone());
        nai.vibes[index].encoded_information_extracted = Some(extracted);
    }
    Ok(Some(encoded))
}

/// One line per vibe-carrying request, read back off the body that is
/// actually sent.
///
/// Normalising happens on NovelAI side, so nothing about it is observable
/// locally and this is the only confirmation that the flag left the machine.
/// Reading the built body rather than the params also keeps the pre-flight
/// validation build in `commands::novelai` from doubling every line. The
/// tokens themselves are never logged.
fn log_vibe_summary(body: &serde_json::Value) {
    let Some(parameters) = body.get("parameters") else {
        return;
    };
    let Some(refs) = parameters
        .get("reference_image_multiple")
        .and_then(|v| v.as_array())
    else {
        return;
    };
    let null = serde_json::Value::Null;
    log::info!(
        "NovelAI vibe transfer: {} reference(s), strengths {}, normalize {}",
        refs.len(),
        parameters
            .get("reference_strength_multiple")
            .unwrap_or(&null),
        parameters
            .get("normalize_reference_strength_multiple")
            .unwrap_or(&null)
    );
}

/// One line per character-carrying request, read back off the body that is
/// actually sent.
///
/// Placement is decided entirely on NovelAI's side, so when a character
/// ignores its circle this line is the only local proof of whether the
/// centres, `use_coords` and `params_version` left the machine at all.
/// Prompt text and tokens are never logged; only counts and coordinates.
fn log_character_summary(body: &serde_json::Value) {
    let Some(parameters) = body.get("parameters") else {
        return;
    };
    let Some(captions) = parameters
        .get("v4_prompt")
        .and_then(|p| p.get("caption"))
        .and_then(|c| c.get("char_captions"))
        .and_then(|c| c.as_array())
    else {
        return;
    };
    if captions.is_empty() {
        return;
    }
    let centers: Vec<String> = captions
        .iter()
        .map(|c| {
            c.get("centers")
                .map(|v| v.to_string())
                .unwrap_or_else(|| "none".into())
        })
        .collect();
    let null = serde_json::Value::Null;
    log::info!(
        "NovelAI characters: model={} params_version={} use_coords={} v4.use_coords={} v4.use_order={} centers=[{}]",
        body.get("model").unwrap_or(&null),
        parameters.get("params_version").unwrap_or(&null),
        parameters.get("use_coords").unwrap_or(&null),
        parameters
            .get("v4_prompt")
            .and_then(|p| p.get("use_coords"))
            .unwrap_or(&null),
        parameters
            .get("v4_prompt")
            .and_then(|p| p.get("use_order"))
            .unwrap_or(&null),
        centers.join(", ")
    );
}

/// One line per Precise Reference-carrying request; image bytes are never logged.
fn log_director_reference_summary(body: &serde_json::Value) {
    let Some(parameters) = body.get("parameters") else {
        return;
    };
    let Some(images) = parameters
        .get("director_reference_images")
        .and_then(|v| v.as_array())
    else {
        return;
    };
    let null = serde_json::Value::Null;
    let descs: Vec<&str> = parameters
        .get("director_reference_descriptions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .map(|d| {
                    d.pointer("/caption/base_caption")
                        .and_then(|s| s.as_str())
                        .unwrap_or("?")
                })
                .collect()
        })
        .unwrap_or_default();
    log::info!(
        "NovelAI precise reference: model={} count={} descriptions={:?} strengths={} secondary_strengths={}",
        body.get("model").unwrap_or(&null),
        images.len(),
        descs,
        parameters
            .get("director_reference_strength_values")
            .unwrap_or(&null),
        parameters
            .get("director_reference_secondary_strength_values")
            .unwrap_or(&null)
    );
}

/// Hand the freshly minted tokens back to the client that asked for them.
///
/// The client stores them next to the image it sent, so the same vibe costs
/// nothing on the next generation or after a restart. Only clients that own
/// the prompt apply the payload, the way they already filter previews.
fn emit_vibe_encodings(sink: &EventSink, prompt_id: &str, params: &GenerationParams) {
    let Some(nai) = params.novelai.as_ref() else {
        return;
    };
    let vibes: Vec<serde_json::Value> = nai
        .vibes
        .iter()
        .enumerate()
        .filter_map(|(index, vibe)| {
            let encoding = vibe.encoding.as_deref().filter(|s| !s.is_empty())?;
            Some(serde_json::json!({
                "index": index,
                "encoding": encoding,
                "encoded_model": vibe.encoded_model,
                "encoded_information_extracted": vibe.encoded_information_extracted,
            }))
        })
        .collect();
    if vibes.is_empty() {
        return;
    }
    sink.emit(
        "novelai:vibes_encoded",
        serde_json::json!({ "prompt_id": prompt_id, "vibes": vibes }),
    );
}

fn vibe_cache_get(key: &str) -> Option<String> {
    let cache = VIBE_CACHE.get_or_init(Default::default).lock().ok()?;
    cache.get(key).cloned()
}

fn vibe_cache_put(key: String, encoding: String) {
    let Ok(mut cache) = VIBE_CACHE.get_or_init(Default::default).lock() else {
        return;
    };
    if cache.len() >= VIBE_CACHE_LIMIT {
        cache.clear();
    }
    cache.insert(key, encoding);
}

/// Build the NovelAI request body for a generation.
///
/// Separated from [`run`] so a caller can inspect or price the payload without
/// spending Anlas.
pub fn build_request(params: &GenerationParams) -> Result<serde_json::Value, AppError> {
    let nai = params
        .novelai
        .as_ref()
        .ok_or_else(|| AppError::Other("NovelAI parameters missing from the request".into()))?;

    let model_id = resolve_model_id(params, nai);
    let model = models::find(&model_id)
        .ok_or_else(|| AppError::Other(format!("Unknown NovelAI model: {model_id}")))?;
    let (width, height) = request_dimensions(params.width, params.height)?;

    // Weight syntax is rewritten here rather than in `payload.rs` so that
    // module stays a pure description of NovelAI's request shape, and so the
    // rewrite covers character prompts too (they reach `payload::build`
    // through `nai`, not through `PayloadInput`).
    let nai = with_novelai_prompt_syntax(nai);

    let input = payload::PayloadInput {
        positive_prompt: prompt_syntax::to_novelai(&params.positive_prompt),
        negative_prompt: prompt_syntax::to_novelai(&params.negative_prompt),
        // NovelAI rejects any dimension that is not a multiple of 64. The UI
        // already snaps, so this is the backstop for a preset or a restored
        // gallery setting that predates that.
        width,
        height,
        steps: params.steps,
        cfg: params.cfg,
        seed: params.seed,
        // From the NovelAI block, not `params.sampler_name`: that one still
        // names the ComfyUI sampler used by the free local post-process.
        sampler: if nai.sampler.trim().is_empty() {
            "k_euler_ancestral".to_string()
        } else {
            nai.sampler.clone()
        },
        n_samples: params.batch_size,
        input_image: params.input_image.clone(),
        mask_image: params.mask_image.clone(),
    };

    payload::build(&input, &nai, model).map_err(AppError::Other)
}

/// `action` value that routes a request to the standalone upscaler instead of
/// to a generation.
///
/// It is deliberately not one of the values `payload::normalise_action`
/// understands: if an upscale ever reached the generation path, that function
/// would fold this back to "generate" and NovelAI would bill a whole new image
/// for it.
pub const UPSCALE_ACTION: &str = "upscale";

/// Standalone on-demand face detailing action on an existing image.
pub const FACE_DETAIL_ACTION: &str = "face_detail";

/// Standalone on-demand local ComfyUI refine/upscale action on an existing image.
pub const LOCAL_REFINE_ACTION: &str = "local_refine";

/// NovelAI's upscaler enlarges by a fixed 2x. Not sent: the endpoint takes no
/// factor, and NovelAI's web client records an upscale as twice the source
/// size. (It was 4x on the old api.novelai.net route.) Mirrored by
/// `UPSCALE_FACTOR` in `novelaiEnhance.ts`.
pub const UPSCALE_SCALE: u32 = 2;

/// The largest input the upscaler accepts.
///
/// Read as an area rather than as a pair of side limits, which is how NovelAI's
/// own client behaves: a tall portrait can be well over the square root of this
/// on one side and still be upscalable, because it is under this many pixels in
/// total. It is also exactly where their price table stops, which is the same
/// boundary seen from the other direction: an image they will not quote is an
/// image they will not upscale. Mirrored in `novelaiEnhance.ts` so the button
/// can say so before the click.
pub const UPSCALE_MAX_PIXELS: u64 = 3_145_728;

/// What `/ai/upscale` needs: the image and the size it currently is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpscaleInput {
    /// Base64 PNG, with any `data:` prefix already stripped.
    pub image: String,
    pub width: u32,
    pub height: u32,
}

/// Is this request a plain upscale rather than a generation?
pub fn is_upscale_request(params: &GenerationParams) -> bool {
    params
        .novelai
        .as_ref()
        .is_some_and(|nai| nai.action == UPSCALE_ACTION)
}

/// Is this request an on-demand face detailing pass on an existing image?
pub fn is_face_detail_request(params: &GenerationParams) -> bool {
    params
        .novelai
        .as_ref()
        .is_some_and(|nai| nai.action == FACE_DETAIL_ACTION)
}

/// Is this request an on-demand local ComfyUI refine/upscale pass?
pub fn is_local_refine_request(params: &GenerationParams) -> bool {
    params
        .novelai
        .as_ref()
        .is_some_and(|nai| nai.action == LOCAL_REFINE_ACTION)
}

/// Whether this request needs a NovelAI API key before queueing.
pub fn requires_api_key(params: &GenerationParams) -> bool {
    if is_local_refine_request(params) {
        return false;
    }
    if is_face_detail_request(params) {
        return params
            .novelai
            .as_ref()
            .is_none_or(|nai| nai.face_detail.uses_novelai_engine());
    }
    true
}

fn require_input_image<'a>(params: &'a GenerationParams, label: &str) -> Result<&'a str, AppError> {
    params
        .input_image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Other(format!("{label} needs an image to work on.")))
}

fn normalize_local_refine_params(params: &GenerationParams) -> GenerationParams {
    let mut derived = params.clone();
    derived.save_pre_upscale_image = false;
    derived.upscale_enabled = true;
    if derived.upscale_method == enhance::ENHANCE_UPSCALE_METHOD {
        derived.upscale_method = if derived
            .upscale_model
            .as_deref()
            .is_some_and(|m| !m.trim().is_empty())
        {
            "model".to_string()
        } else {
            "algorithmic".to_string()
        };
    }
    if let Some(nai) = derived.novelai.as_mut() {
        nai.action = "generate".to_string();
        nai.local_post_process = true;
        nai.face_detail.enabled = false;
        nai.save_pre_face_detail = false;
    }
    derived
}

fn normalize_face_detail_params(params: &GenerationParams) -> GenerationParams {
    let mut derived = params.clone();
    derived.save_pre_upscale_image = false;
    derived.upscale_enabled = false;
    if let Some(nai) = derived.novelai.as_mut() {
        nai.action = "generate".to_string();
        nai.face_detail.enabled = true;
        nai.save_pre_face_detail = false;
        if !nai.face_detail.uses_novelai_engine() {
            nai.local_post_process = true;
        }
    }
    derived
}

fn local_refine_preflight(params: &GenerationParams) -> Result<(), AppError> {
    require_input_image(params, "Local refine")?;
    let probe = normalize_local_refine_params(params);
    if !crate::templates::upscale_standalone::can_run(&probe) {
        return Err(AppError::Other(
            "Local refine requires a local checkpoint unless using SeedVR2, Kandinsky ImageSR 2.0, or pure pixel upscale (denoise = 0)."
                .into(),
        ));
    }
    Ok(())
}

fn face_detail_preflight(params: &GenerationParams) -> Result<(), AppError> {
    require_input_image(params, "Face detail")?;
    let nai = params
        .novelai
        .as_ref()
        .ok_or_else(|| AppError::Other("Missing NovelAI parameters.".into()))?;
    if !nai.face_detail.uses_novelai_engine() {
        let has_ckpt = nai
            .local_checkpoint
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty());
        if !has_ckpt {
            return Err(AppError::Other(
                "Local face detailer requires a local checkpoint.".into(),
            ));
        }
    } else if models::find(&params.checkpoint).is_none() {
        return Err(AppError::Other(format!(
            "Unknown NovelAI model: {}",
            params.checkpoint
        )));
    }
    Ok(())
}

/// Read an upscale request, or say why it is not one that can be sent.
///
/// The size is taken from `params` rather than decoded out of the PNG: the
/// caller reads it off the decoded bitmap it is about to send, so this is the
/// same number, and NovelAI rejects a mismatch loudly enough that guessing here
/// would only hide where it came from.
pub fn upscale_input(params: &GenerationParams) -> Result<UpscaleInput, String> {
    let image = params
        .input_image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("Upscaling needs an image to work on.")?;

    let (width, height) = (params.width, params.height);
    if width == 0 || height == 0 {
        return Err("The image's size is unknown, so it cannot be upscaled.".into());
    }

    let pixels = u64::from(width) * u64::from(height);
    if pixels > UPSCALE_MAX_PIXELS {
        return Err(format!(
            "NovelAI's upscaler takes images up to {UPSCALE_MAX_PIXELS} pixels; \
             this one is {width}x{height} ({pixels}). Use Enhance to enlarge it instead."
        ));
    }

    Ok(UpscaleInput {
        image: payload::strip_data_url(image).to_string(),
        width,
        height,
    })
}

/// Check a request before a prompt id is minted.
///
/// Both entry points (the Tauri command and the browser route) call this so a
/// bad request fails their own call rather than arriving later as an
/// `execution_error` against an id the frontend has already committed to.
pub fn preflight(params: &GenerationParams) -> Result<(), AppError> {
    if is_upscale_request(params) {
        upscale_input(params).map(|_| ()).map_err(AppError::Other)
    } else if is_local_refine_request(params) {
        local_refine_preflight(params)
    } else if is_face_detail_request(params) {
        face_detail_preflight(params)
    } else {
        build_request(params).map(|_| ())
    }
}

/// NovelAI's dimension grid. Its own UI steps 1024 -> 1088 -> 1152.
const DIMENSION_STEP: u32 = 64;

/// Round a pixel dimension onto NovelAI's grid, never below one full step.
fn snap_dimension(px: u32) -> u32 {
    let snapped = (px.saturating_add(DIMENSION_STEP / 2) / DIMENSION_STEP) * DIMENSION_STEP;
    snapped.max(DIMENSION_STEP)
}

/// The longest side a request may have. This is a memory bound, not
/// NovelAI's own size policy (NovelAI still rejects sizes it does not
/// serve): at 4096x4096 the upload resize allocates at most 64 MiB, and it
/// stays above every size the dimension controls offer.
const MAX_REQUEST_SIDE: u32 = 4096;

/// Snap a request's size onto NovelAI's grid, refusing sizes too large to handle.
///
/// Checked before any Anlas are spent and before an uploaded source is
/// resized to the canvas: that resize allocates the full target bitmap, so an
/// unchecked 200000x200000 request would try to allocate about 160 GB.
fn request_dimensions(width: u32, height: u32) -> Result<(u32, u32), AppError> {
    let (snapped_w, snapped_h) = (snap_dimension(width), snap_dimension(height));
    if snapped_w > MAX_REQUEST_SIDE || snapped_h > MAX_REQUEST_SIDE {
        return Err(AppError::Other(format!(
            "NovelAI requests are limited to {MAX_REQUEST_SIDE}px on a side; \
             {width}x{height} is too large."
        )));
    }
    Ok((snapped_w, snapped_h))
}

/// Whether an image field holds a ComfyUI upload name rather than image data.
///
/// The img2img and inpainting tabs upload their source through ComfyUI's
/// `/upload/image` and keep the returned filename, which is what reaches this
/// module as `input_image` / `mask_image`. NovelAI takes the pixels, base64
/// encoded, so a name has to be resolved before the payload is built. Base64
/// never contains a `.` and a data URL announces itself, which keeps the two
/// apart without parsing either.
fn looks_like_upload_name(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && !value.starts_with("data:") && value.contains('.')
}

/// Decode an uploaded source and re-encode it as a base64 PNG at the
/// request's exact size.
///
/// NovelAI's img2img and infill take the image at the canvas size, and the
/// app's resolution is the user's choice rather than the image's, so the
/// source is fitted to the request and never the other way round (NovelAI's
/// own site does the same). A mask is snapped onto NovelAI's 8x8 latent grid
/// (`infill::quantize_mask_to_latent_grid`) so curved edges never turn into
/// fractional grey halos at latent resolution.
///
/// CPU-bound: call it from `spawn_blocking`.
fn encode_upload_for_novelai(
    bytes: &[u8],
    width: u32,
    height: u32,
    mask: bool,
) -> Result<String, AppError> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| AppError::Other(format!("could not decode the image: {e}")))?;
    if mask {
        let luma = infill::extract_mask_luma(&img);
        let (_, full_mask) = infill::quantize_mask_to_latent_grid(&luma, width, height);
        let buf = infill::encode_binary_mask_png(&full_mask).map_err(AppError::Other)?;
        return Ok(base64::engine::general_purpose::STANDARD.encode(&buf));
    }
    let mut rgba = img.to_rgba8();
    infill::scrub_stealth_alpha_if_opaque(&mut rgba);
    let fitted = if rgba.width() != width || rgba.height() != height {
        image::imageops::resize(&rgba, width, height, image::imageops::FilterType::Lanczos3)
    } else {
        rgba
    };
    let buf = infill::encode_infill_image_png(&fitted).map_err(AppError::Other)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&buf))
}

const MAX_OUTPAINT_CANVAS_SIDE: u32 = 8192;
const MAX_OUTPAINT_CANVAS_PIXELS: u64 = 40_000_000;

struct OutpaintPrepared {
    padded_rgba: image::RgbaImage,
    padded_b64: String,
    low_mask: image::GrayImage,
    mask_b64: String,
    out_w: u32,
    out_h: u32,
    composite_w: u32,
    composite_h: u32,
    req_w: u32,
    req_h: u32,
    source_crop: Option<(u32, u32, u32, u32)>,
    dilate_blocks: u32,
    feather_px: u32,
}

fn edge_clamp_pad_rgba(
    src: &image::RgbaImage,
    out_w: u32,
    out_h: u32,
    offset_x: u32,
    offset_y: u32,
) -> image::RgbaImage {
    let (src_w, src_h) = src.dimensions();
    let mut padded = image::RgbaImage::from_pixel(out_w, out_h, image::Rgba([128, 128, 128, 255]));
    for y in 0..out_h {
        let sy = y.saturating_sub(offset_y).min(src_h.saturating_sub(1));
        for x in 0..out_w {
            let sx = x.saturating_sub(offset_x).min(src_w.saturating_sub(1));
            padded.put_pixel(x, y, *src.get_pixel(sx, sy));
        }
    }
    padded
}

fn split_snap_margin(extra: u32, pad_near: u32, pad_far: u32) -> u32 {
    if extra == 0 {
        return 0;
    }
    let total = u64::from(pad_near).saturating_add(u64::from(pad_far));
    if total == 0 {
        extra / 2
    } else {
        let ratio = (pad_near as f64) / (total as f64);
        ((f64::from(extra) * ratio).round() as u32).min(extra)
    }
}

/// Build a padded RGBA base image plus an 8x8-quantized binary mask and request
/// PNGs fitted within NovelAI's 3 MP API resolution ceiling (`3,145,728` px)
/// using a single uniform source scale so the input image is never stretched.
#[allow(clippy::too_many_arguments)]
fn build_outpaint_for_novelai(
    bytes: &[u8],
    top: u32,
    bottom: u32,
    left: u32,
    right: u32,
    feather: u32,
    max_resolution: bool,
    composite_at_request_size: bool,
) -> Result<OutpaintPrepared, AppError> {
    use image::{imageops, Luma, RgbaImage};
    let mut src = image::load_from_memory(bytes)
        .map_err(|e| AppError::Other(format!("could not decode the image: {e}")))?
        .to_rgba8();
    infill::scrub_stealth_alpha_if_opaque(&mut src);
    let (src_w, src_h) = src.dimensions();
    let out_w = src_w.saturating_add(left).saturating_add(right);
    let out_h = src_h.saturating_add(top).saturating_add(bottom);
    if out_w == 0
        || out_h == 0
        || out_w > MAX_OUTPAINT_CANVAS_SIDE
        || out_h > MAX_OUTPAINT_CANVAS_SIDE
        || u64::from(out_w) * u64::from(out_h) > MAX_OUTPAINT_CANVAS_PIXELS
    {
        return Err(AppError::Other(format!(
            "Outpaint canvas {out_w}x{out_h} exceeds maximum supported size ({MAX_OUTPAINT_CANVAS_SIDE}px per side)."
        )));
    }
    let (req_w, req_h) = if max_resolution {
        infill::max_resolution_for_aspect(out_w, out_h, infill::MAX_INFILL_PIXELS)
    } else {
        infill::fit_infill_dimensions(out_w, out_h)
    };

    // Scale uniformly by a single scalar so the source image is never distorted
    // when fitting or snapping onto NovelAI's 64px grid.
    let scale = (f64::from(req_w) / f64::from(out_w)).min(f64::from(req_h) / f64::from(out_h));
    let used_w = ((f64::from(out_w) * scale).round() as u32).clamp(1, req_w);
    let used_h = ((f64::from(out_h) * scale).round() as u32).clamp(1, req_h);
    let extra_x = req_w.saturating_sub(used_w);
    let extra_y = req_h.saturating_sub(used_h);
    let extra_left = split_snap_margin(extra_x, left, right);
    let extra_top = split_snap_margin(extra_y, top, bottom);

    let placed_w = ((f64::from(src_w) * scale).round() as u32).clamp(1, used_w);
    let placed_h = ((f64::from(src_h) * scale).round() as u32).clamp(1, used_h);
    let placed_left_in_used = if left == 0 && right > 0 {
        0
    } else if right == 0 && left > 0 {
        used_w - placed_w
    } else {
        ((f64::from(left) * scale).round() as u32).min(used_w - placed_w)
    };
    let placed_top_in_used = if top == 0 && bottom > 0 {
        0
    } else if bottom == 0 && top > 0 {
        used_h - placed_h
    } else {
        ((f64::from(top) * scale).round() as u32).min(used_h - placed_h)
    };
    let placed_left = extra_left + placed_left_in_used;
    let placed_top = extra_top + placed_top_in_used;

    let placed_src_cow;
    let placed_src: &RgbaImage = if placed_w != src_w || placed_h != src_h {
        placed_src_cow = imageops::resize(&src, placed_w, placed_h, imageops::FilterType::Lanczos3);
        &placed_src_cow
    } else {
        &src
    };
    let req_padded = edge_clamp_pad_rgba(placed_src, req_w, req_h, placed_left, placed_top);

    let composite_at_req =
        composite_at_request_size || (max_resolution && (req_w > out_w || req_h > out_h));

    let eff_left = placed_left;
    let eff_right = req_w.saturating_sub(placed_left.saturating_add(placed_w));
    let eff_top = placed_top;
    let eff_bottom = req_h.saturating_sub(placed_top.saturating_add(placed_h));

    let overlap_x = if feather > 0 {
        ((f64::from(feather) * 0.5 * scale).round() as u32).min(placed_w / 4)
    } else {
        0
    };
    let overlap_y = if feather > 0 {
        ((f64::from(feather) * 0.5 * scale).round() as u32).min(placed_h / 4)
    } else {
        0
    };

    let mask_left = if composite_at_req {
        eff_left > 0
    } else {
        left > 0
    };
    let mask_right = if composite_at_req {
        eff_right > 0
    } else {
        right > 0
    };
    let mask_top = if composite_at_req {
        eff_top > 0
    } else {
        top > 0
    };
    let mask_bottom = if composite_at_req {
        eff_bottom > 0
    } else {
        bottom > 0
    };

    let mut req_mask = image::GrayImage::new(req_w, req_h);
    for y in 0..req_h {
        for x in 0..req_w {
            let in_left = mask_left && x < placed_left + overlap_x;
            let in_right = mask_right && x >= placed_left + placed_w - overlap_x;
            let in_top = mask_top && y < placed_top + overlap_y;
            let in_bottom = mask_bottom && y >= placed_top + placed_h - overlap_y;
            let val = if in_left || in_right || in_top || in_bottom {
                255
            } else {
                0
            };
            req_mask.put_pixel(x, y, Luma([val]));
        }
    }

    let (low_mask, full_mask) = infill::quantize_mask_to_latent_grid(&req_mask, req_w, req_h);
    let img_buf = infill::encode_infill_image_png(&req_padded).map_err(AppError::Other)?;
    let mask_buf = infill::encode_binary_mask_png(&full_mask).map_err(AppError::Other)?;

    // Ensure the two-pass box-blur feather radius never pulls composite weight below
    // 1.0 over the edge-clamped padding zone itself, even after bilinear upscaling
    // back to the composite target resolution.
    let (dilate_blocks, feather_px) = if feather == 0 {
        (0, 0)
    } else {
        let min_overlap = [
            (mask_left || mask_right).then_some(overlap_x),
            (mask_top || mask_bottom).then_some(overlap_y),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(0);
        let max_safe_r = min_overlap.saturating_add(infill::LATENT_BLOCK.saturating_sub(2)) / 2;
        (1, feather.clamp(2, 16).min(max_safe_r))
    };

    let (padded_rgba, composite_w, composite_h, source_crop) = if composite_at_req {
        (req_padded, req_w, req_h, None)
    } else if out_w == req_w && out_h == req_h {
        (req_padded, out_w, out_h, None)
    } else {
        let padded_full = edge_clamp_pad_rgba(&src, out_w, out_h, left, top);
        let crop_rect =
            (used_w < req_w || used_h < req_h).then_some((extra_left, extra_top, used_w, used_h));
        (padded_full, out_w, out_h, crop_rect)
    };

    let engine = base64::engine::general_purpose::STANDARD;
    Ok(OutpaintPrepared {
        padded_rgba,
        padded_b64: engine.encode(&img_buf),
        low_mask,
        mask_b64: engine.encode(&mask_buf),
        out_w,
        out_h,
        composite_w,
        composite_h,
        req_w,
        req_h,
        source_crop,
        dilate_blocks,
        feather_px,
    })
}

async fn load_image_field_bytes(
    state: &Arc<AppState>,
    raw: &str,
    kind: &str,
) -> Result<Vec<u8>, AppError> {
    let trimmed = raw.trim();
    if looks_like_upload_name(trimmed) {
        state.get_input_image_bytes(trimmed, "").await.map_err(|e| {
            AppError::Other(format!(
                "NovelAI could not load the {kind} '{trimmed}' from ComfyUI: {e}"
            ))
        })
    } else {
        base64::engine::general_purpose::STANDARD
            .decode(payload::strip_data_url(trimmed))
            .map_err(|e| AppError::Other(format!("invalid {kind} image data: {e}")))
    }
}

/// Replace upload names and prepare base/mask PNGs for NovelAI image actions.
///
/// For inpainting and outpainting this also snaps masks onto NovelAI's 8x8
/// latent grid, optionally crops/upscales Focused Inpainting regions to ~1 MP,
/// and returns a client-side composite plan when keeping pixels outside the mask.
async fn resolve_upload_images(
    state: &Arc<AppState>,
    params: &GenerationParams,
) -> Result<
    (
        Option<GenerationParams>,
        Option<Arc<infill::InfillCompositePlan>>,
    ),
    AppError,
> {
    if params.mode == "outpainting" {
        let Some(raw_input) = params
            .input_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Err(AppError::InvalidWorkflow(
                "Outpainting mode requires an input image.".into(),
            ));
        };
        let bytes = load_image_field_bytes(state, raw_input, "outpaint input").await?;
        let top = params.outpaint_top;
        let bottom = params.outpaint_bottom;
        let left = params.outpaint_left;
        let right = params.outpaint_right;
        let feather = params.outpaint_feather;
        let max_resolution = params
            .novelai
            .as_ref()
            .is_some_and(|n| n.outpaint_max_resolution);
        let outpaint_upscale = params
            .novelai
            .as_ref()
            .is_some_and(|n| n.outpaint_upscale_2x);
        let preserve_opaque_alpha = !transparency_requested(params);
        let prepared = tokio::task::spawn_blocking(move || {
            build_outpaint_for_novelai(
                &bytes,
                top,
                bottom,
                left,
                right,
                feather,
                max_resolution,
                outpaint_upscale,
            )
        })
        .await
        .map_err(|e| AppError::Other(format!("outpaint encoding task failed: {e}")))??;
        let mut target = params.clone();
        target.width = prepared.req_w;
        target.height = prepared.req_h;
        target.input_image = Some(prepared.padded_b64);
        target.mask_image = Some(prepared.mask_b64);
        if (prepared.req_w, prepared.req_h) != (prepared.out_w, prepared.out_h) {
            log::info!(
                "NovelAI outpaint: fitted {}x{} canvas -> {}x{} request (max_res={})",
                prepared.out_w,
                prepared.out_h,
                prepared.req_w,
                prepared.req_h,
                max_resolution
            );
        }
        let keep_outside = target
            .novelai
            .as_ref()
            .is_some_and(|n| n.add_original_image);
        if let Some(nai) = target.novelai.as_mut() {
            nai.action = "infill".into();
            if keep_outside {
                nai.add_original_image = false;
            }
        }
        let composite_plan = keep_outside.then(|| {
            Arc::new(infill::InfillCompositePlan {
                base_rgba: prepared.padded_rgba,
                crop: infill::FocusedCropPlan {
                    x: 0,
                    y: 0,
                    w: prepared.composite_w,
                    h: prepared.composite_h,
                    req_w: prepared.req_w,
                    req_h: prepared.req_h,
                },
                quantized_low_mask: prepared.low_mask,
                dilate_blocks: prepared.dilate_blocks,
                feather_px: prepared.feather_px,
                preserve_opaque_alpha,
                source_crop: prepared.source_crop,
            })
        });
        return Ok((Some(target), composite_plan));
    }

    if params.mode == "inpainting" {
        if let (Some(raw_input), Some(raw_mask)) = (
            params
                .input_image
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            params
                .mask_image
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        ) {
            let (image_bytes, mask_bytes) = tokio::try_join!(
                load_image_field_bytes(state, raw_input, "image"),
                load_image_field_bytes(state, raw_mask, "mask"),
            )?;
            let focused = params
                .novelai
                .as_ref()
                .is_some_and(|n| n.focused_inpainting);
            let keep_outside = params
                .novelai
                .as_ref()
                .is_some_and(|n| n.add_original_image);
            let preserve_opaque_alpha = !transparency_requested(params);
            let _ = request_dimensions(params.width, params.height)?;
            let req_dims = infill::fit_infill_dimensions(params.width, params.height);

            let prepared = tokio::task::spawn_blocking(move || -> Result<_, AppError> {
                let mut base_rgba = image::load_from_memory(&image_bytes)
                    .map_err(|e| AppError::Other(format!("could not decode input image: {e}")))?
                    .to_rgba8();
                infill::scrub_stealth_alpha_if_opaque(&mut base_rgba);

                let mask_img = image::load_from_memory(&mask_bytes)
                    .map_err(|e| AppError::Other(format!("could not decode mask image: {e}")))?;
                let mut mask_luma = infill::extract_mask_luma(&mask_img);

                let engine = base64::engine::general_purpose::STANDARD;
                if focused {
                    let (base_w, base_h) = base_rgba.dimensions();
                    if mask_luma.dimensions() != (base_w, base_h) {
                        mask_luma = image::imageops::resize(
                            &mask_luma,
                            base_w,
                            base_h,
                            image::imageops::FilterType::Nearest,
                        );
                    }
                    let crop =
                        infill::plan_focused_crop(&mask_luma, base_w, base_h).ok_or_else(|| {
                            AppError::InvalidWorkflow("Inpainting mask is empty.".into())
                        })?;
                    let cropped_img =
                        image::imageops::crop_imm(&base_rgba, crop.x, crop.y, crop.w, crop.h)
                            .to_image();
                    let resized_img = if crop.w != crop.req_w || crop.h != crop.req_h {
                        image::imageops::resize(
                            &cropped_img,
                            crop.req_w,
                            crop.req_h,
                            image::imageops::FilterType::Lanczos3,
                        )
                    } else {
                        cropped_img
                    };
                    let img_buf =
                        infill::encode_infill_image_png(&resized_img).map_err(AppError::Other)?;

                    let cropped_mask =
                        image::imageops::crop_imm(&mask_luma, crop.x, crop.y, crop.w, crop.h)
                            .to_image();
                    let (low_mask, full_mask) =
                        infill::quantize_mask_to_latent_grid(&cropped_mask, crop.req_w, crop.req_h);
                    if !infill::mask_has_selection(&low_mask) {
                        return Err(AppError::InvalidWorkflow(
                            "Inpainting mask is empty.".into(),
                        ));
                    }
                    let mask_buf =
                        infill::encode_binary_mask_png(&full_mask).map_err(AppError::Other)?;

                    Ok((
                        engine.encode(&img_buf),
                        engine.encode(&mask_buf),
                        crop.req_w,
                        crop.req_h,
                        Some((base_w, base_h, crop)),
                        Some(Arc::new(infill::InfillCompositePlan {
                            base_rgba,
                            crop,
                            quantized_low_mask: low_mask,
                            dilate_blocks: infill::DEFAULT_DILATE_BLOCKS,
                            feather_px: infill::DEFAULT_FEATHER_PX,
                            preserve_opaque_alpha,
                            source_crop: None,
                        })),
                    ))
                } else {
                    let (base_w, base_h) = base_rgba.dimensions();
                    let (canvas_w, canvas_h) = req_dims;
                    let req_cow;
                    let req_img: &image::RgbaImage = if (base_w, base_h) != (canvas_w, canvas_h) {
                        req_cow = image::imageops::resize(
                            &base_rgba,
                            canvas_w,
                            canvas_h,
                            image::imageops::FilterType::Lanczos3,
                        );
                        &req_cow
                    } else {
                        &base_rgba
                    };
                    let img_buf =
                        infill::encode_infill_image_png(req_img).map_err(AppError::Other)?;

                    let (low_mask, full_mask) =
                        infill::quantize_mask_to_latent_grid(&mask_luma, canvas_w, canvas_h);
                    if !infill::mask_has_selection(&low_mask) {
                        return Err(AppError::InvalidWorkflow(
                            "Inpainting mask is empty.".into(),
                        ));
                    }
                    let mask_buf =
                        infill::encode_binary_mask_png(&full_mask).map_err(AppError::Other)?;

                    let composite_plan = keep_outside.then(|| {
                        Arc::new(infill::InfillCompositePlan {
                            base_rgba,
                            crop: infill::FocusedCropPlan {
                                x: 0,
                                y: 0,
                                w: base_w,
                                h: base_h,
                                req_w: canvas_w,
                                req_h: canvas_h,
                            },
                            quantized_low_mask: low_mask,
                            dilate_blocks: infill::DEFAULT_DILATE_BLOCKS,
                            feather_px: infill::DEFAULT_FEATHER_PX,
                            preserve_opaque_alpha,
                            source_crop: None,
                        })
                    });

                    Ok((
                        engine.encode(&img_buf),
                        engine.encode(&mask_buf),
                        canvas_w,
                        canvas_h,
                        None,
                        composite_plan,
                    ))
                }
            })
            .await
            .map_err(|e| AppError::Other(format!("inpainting encoding task failed: {e}")))??;

            let (img_b64, mask_b64, req_w, req_h, focused_info, composite_plan) = prepared;
            let mut target = params.clone();
            target.width = req_w;
            target.height = req_h;
            target.input_image = Some(img_b64);
            target.mask_image = Some(mask_b64);
            if let Some(nai) = target.novelai.as_mut() {
                nai.action = "infill".into();
                if let Some((base_w, base_h, crop)) = focused_info {
                    if nai.use_coords {
                        infill::remap_characters_to_crop(
                            &mut nai.characters,
                            &crop,
                            base_w,
                            base_h,
                        );
                    }
                    nai.add_original_image = false;
                    log::info!(
                        "NovelAI focused infill: crop ({},{},{}x{}) -> {}x{} on {}x{} base",
                        crop.x,
                        crop.y,
                        crop.w,
                        crop.h,
                        crop.req_w,
                        crop.req_h,
                        base_w,
                        base_h
                    );
                } else if keep_outside {
                    nai.add_original_image = false;
                }
                if focused_info.is_none() && (req_w, req_h) != (params.width, params.height) {
                    log::info!(
                        "NovelAI infill: fitted {}x{} canvas -> {}x{} request",
                        params.width,
                        params.height,
                        req_w,
                        req_h
                    );
                }
            }
            return Ok((Some(target), composite_plan));
        }
    }

    let (width, height) = request_dimensions(params.width, params.height)?;
    let mut resolved: Option<GenerationParams> = None;
    let fields = [
        ("image", false, params.input_image.as_deref()),
        ("mask", true, params.mask_image.as_deref()),
    ];
    for (kind, mask, field) in fields {
        let Some(name) = field.filter(|value| looks_like_upload_name(value)) else {
            continue;
        };
        let name = name.trim().to_string();
        let bytes = state.get_input_image_bytes(&name, "").await.map_err(|e| {
            AppError::Other(format!(
                "NovelAI could not load the {kind} '{name}' from ComfyUI: {e}"
            ))
        })?;
        let encoded = tokio::task::spawn_blocking(move || {
            encode_upload_for_novelai(&bytes, width, height, mask)
        })
        .await
        .map_err(|e| AppError::Other(format!("image encoding task failed: {e}")))?
        .map_err(|e| {
            AppError::Other(format!(
                "NovelAI could not prepare the {kind} '{name}': {e}"
            ))
        })?;
        log::info!("NovelAI {kind}: resolved upload '{name}' into a {width}x{height} PNG");
        let target = resolved.get_or_insert_with(|| params.clone());
        if mask {
            target.mask_image = Some(encoded);
        } else {
            target.input_image = Some(encoded);
        }
    }
    Ok((resolved, None))
}

/// Copy the NovelAI block with every character prompt rewritten into NovelAI
/// weight syntax.
///
/// Character prompts come from the same textareas as the main prompt, so they
/// carry the same ComfyUI-syntax weights and need the same treatment.
fn with_novelai_prompt_syntax(nai: &params::NovelAiParams) -> params::NovelAiParams {
    let mut out = nai.clone();
    for character in &mut out.characters {
        character.prompt = prompt_syntax::to_novelai(&character.prompt);
        character.negative_prompt = prompt_syntax::to_novelai(&character.negative_prompt);
    }
    out
}

/// What a finished [`run`] leaves behind for its caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunOutcome {
    /// The generation is over. The caller owns queue cleanup.
    Completed,
    /// A free local ComfyUI post-process is now in flight under the *same*
    /// prompt id. The ComfyUI websocket will emit the remaining progress and
    /// the terminal `executing { node: null }`, and finishes the queue entry
    /// itself, so the caller must leave the queue alone.
    HandedOff,
}

/// Run a NovelAI generation to completion, emitting progress as it goes.
///
/// Errors are emitted as `comfyui:execution_error` *and* returned, so a caller
/// that spawned this can log while the frontend clears its pending state.
pub async fn run(
    state: Arc<AppState>,
    sink: EventSink,
    prompt_id: String,
    params: GenerationParams,
    credential: NaiCredential,
) -> Result<RunOutcome, AppError> {
    match run_inner(&state, &sink, &prompt_id, &params, &credential).await {
        Ok(outcome) => Ok(outcome),
        // Cancelled while it waited for the account, or mid-request. The
        // frontend already dropped the prompt, so an error event would only
        // put a failure toast on something the user stopped on purpose.
        Err(err) if state.prompt_queue.is_cancelled(&prompt_id) => {
            log::info!("NovelAI {prompt_id} cancelled ({err})");
            state.prompt_queue.cleanup_alias(&prompt_id);
            Ok(RunOutcome::Completed)
        }
        Err(err) => {
            sink.emit(
                "comfyui:execution_error",
                serde_json::json!({
                    "prompt_id": prompt_id,
                    "error": err.to_string(),
                    "exception_message": err.to_string(),
                    "node_type": "NovelAI",
                }),
            );
            Err(err)
        }
    }
}

async fn run_inner(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
    credential: &NaiCredential,
) -> Result<RunOutcome, AppError> {
    if is_local_refine_request(params) {
        return run_on_demand_local_refine(state, sink, prompt_id, params).await;
    }
    if is_face_detail_request(params) {
        return run_on_demand_face_detail(state, sink, prompt_id, params, credential).await;
    }

    // Queued behind any other generation on this account, and dropped from the
    // line if the user cancels while it waits.
    let client = NovelAiClient::new(&state.http_client, credential.as_str())?
        .cancel_when(|| state.prompt_queue.is_cancelled(prompt_id));

    // Checked before anything else touches the payload. An upscale has no
    // prompt to encode, no vibes to pay for and no steps to report against, so
    // every line below this would be work done for a request that uses none of
    // it.
    if is_upscale_request(params) {
        return run_upscale(state, sink, prompt_id, params, &client).await;
    }

    // The client has to exist before the payload does: vibe references are
    // encoded over the network, and V4 will not take the raw images.
    let encoded = encode_pending_vibes(&client, params).await?;
    if let Some(encoded) = encoded.as_ref() {
        emit_vibe_encodings(sink, prompt_id, encoded);
    }
    // The img2img and inpainting tabs hand over ComfyUI upload names, not
    // pixels. NovelAI cannot read those, so they become the base64 PNGs it
    // takes before the payload exists, and before any Anlas are spent.
    let (with_uploads, infill_composite) =
        resolve_upload_images(state, encoded.as_ref().unwrap_or(params)).await?;
    // What the request is actually built from: vibes encoded, upload names
    // resolved to pixels. The face pass builds its crop requests from the same
    // thing so it inherits the encoded vibes rather than re-paying for them.
    let resolved = with_uploads.as_ref().or(encoded.as_ref()).unwrap_or(params);
    let (base_override, char_pr_plan, char_pr_skip) =
        char_pr::prepare_base_request(state, resolved, transparency_requested(resolved)).await;
    if let Some(reason) = char_pr_skip {
        char_pr::notify(sink, prompt_id, "skipped", reason.as_str());
    }
    let body = build_request(base_override.as_ref().unwrap_or(resolved))?;
    log_vibe_summary(&body);
    log_character_summary(&body);
    log_director_reference_summary(&body);
    // Read off the body rather than `params`: Medium effort pins its own step
    // count, and the bar has to fill at the step NovelAI actually stops on.
    let steps = body
        .pointer("/parameters/steps")
        .and_then(|v| v.as_u64())
        .map_or(params.steps, |v| v as u32)
        .max(1);

    sink.emit(
        "comfyui:progress",
        serde_json::json!({ "prompt_id": prompt_id, "value": 0, "max": steps, "node": "NovelAI" }),
    );

    // The streaming endpoint costs the same as the batch one and gives the
    // preview frames the UI already knows how to render.
    let images = client
        .generate_stream(&body, |event| {
            if state.prompt_queue.is_cancelled(prompt_id) {
                return;
            }
            match event {
                StreamEvent::Intermediate { image, step, .. } => {
                    if let Some(temp) = crate::temp_images::save(&image, "png") {
                        sink.emit(
                            "comfyui:preview",
                            serde_json::json!({
                                "temp_filename": temp,
                                "format": "png",
                                "prompt_id": prompt_id,
                            }),
                        );
                    }
                    sink.emit(
                        "comfyui:progress",
                        serde_json::json!({
                            "prompt_id": prompt_id,
                            "value": (step + 1).min(steps),
                            "max": steps,
                            "node": "NovelAI",
                        }),
                    );
                }
                StreamEvent::Final { .. } | StreamEvent::Error { .. } => {}
            }
        })
        .await?;

    // A NovelAI character, outpaint-upscale, enhance, or face pass sends more requests,
    // so the account stays with this job until then. Otherwise NovelAI is done
    // with it, and the next queued generation can start while this one finishes locally.
    let face_pass = novelai_face_pass_requested(params);
    let enhance_pass = enhance::is_requested(params);
    let outpaint_upscale = params.mode == "outpainting"
        && params
            .novelai
            .as_ref()
            .is_some_and(|n| n.outpaint_upscale_2x);
    if !face_pass && !enhance_pass && char_pr_plan.is_none() && !outpaint_upscale {
        client.release();
    }

    if state.prompt_queue.is_cancelled(prompt_id) {
        state.prompt_queue.cleanup_alias(prompt_id);
        return Ok(RunOutcome::Completed);
    }

    let mut images = images;
    if let Some(plan) = infill_composite {
        let mut composited = Vec::with_capacity(images.len());
        for png in images {
            let plan = Arc::clone(&plan);
            let merged =
                tokio::task::spawn_blocking(move || infill::apply_composite_to_png(&plan, &png))
                    .await
                    .map_err(|e| AppError::Other(format!("inpaint composite task failed: {e}")))?
                    .map_err(AppError::Other)?;
            composited.push(merged);
        }
        images = composited;
    }
    if outpaint_upscale {
        if let [png] = images.as_slice() {
            if params.save_pre_upscale_image {
                deliver_image(sink, prompt_id, png).await;
            }
            sink.emit(
                "comfyui:progress",
                serde_json::json!({
                    "prompt_id": prompt_id,
                    "value": 0,
                    "max": 1,
                    "node": "NovelAI Upscale",
                }),
            );
            let b64 = base64::engine::general_purpose::STANDARD.encode(png);
            match client.upscale(&b64).await {
                Ok(upscaled) if !upscaled.is_empty() => {
                    images = upscaled
                        .into_iter()
                        .map(|up| crate::metadata::copy_png_text_chunks(png, &up).unwrap_or(up))
                        .collect();
                }
                Ok(_) => {
                    log::warn!(
                        "NovelAI {prompt_id}: outpaint 2x upscale returned no images; delivering outpainted image"
                    );
                    notify_outpaint_upscale(sink, prompt_id, "failed", "run_failed");
                }
                Err(err) => {
                    log::warn!(
                        "NovelAI {prompt_id}: outpaint 2x upscale failed ({err}); delivering outpainted image"
                    );
                    notify_outpaint_upscale(sink, prompt_id, "failed", "run_failed");
                }
            }
        } else {
            log::warn!(
                "NovelAI {prompt_id}: outpaint 2x upscale skipped, it runs on single-image generations only ({} returned)",
                images.len()
            );
            notify_outpaint_upscale(sink, prompt_id, "skipped", "batch");
        }
        if !face_pass && !enhance_pass && char_pr_plan.is_none() {
            client.release();
        }
        if state.prompt_queue.is_cancelled(prompt_id) {
            state.prompt_queue.cleanup_alias(prompt_id);
            return Ok(RunOutcome::Completed);
        }
    }
    if let Some(plan) = char_pr_plan {
        if let [png] = images.as_slice() {
            match char_pr::run_character_pr_pass(
                state, sink, prompt_id, resolved, &plan, &client, png,
            )
            .await
            {
                Ok(Some(composite)) => images = vec![composite],
                Ok(None) => {}
                Err(err) => {
                    log::warn!(
                        "NovelAI {prompt_id}: character PR isolation failed ({err}); delivering the base image"
                    );
                    char_pr::notify(sink, prompt_id, "failed", "run_failed");
                }
            }
        }
        if !face_pass && !enhance_pass {
            client.release();
        }
        if state.prompt_queue.is_cancelled(prompt_id) {
            state.prompt_queue.cleanup_alias(prompt_id);
            return Ok(RunOutcome::Completed);
        }
    }
    let mut nai_enhanced = false;
    if enhance_pass {
        let (next_images, enhanced) = run_enhance_stage(
            state,
            sink,
            prompt_id,
            resolved,
            &client,
            params.save_pre_upscale_image,
            images,
        )
        .await;
        images = next_images;
        nai_enhanced = enhanced;
        if !face_pass {
            client.release();
        }
        if state.prompt_queue.is_cancelled(prompt_id) {
            state.prompt_queue.cleanup_alias(prompt_id);
            return Ok(RunOutcome::Completed);
        }
    }
    let local_requested = crate::templates::upscale_standalone::is_requested(params);
    let faces_then_refine = params
        .novelai
        .as_ref()
        .is_some_and(|n| n.local_pass_order.eq_ignore_ascii_case("faces_then_refine"));
    let save_pre_face = params
        .novelai
        .as_ref()
        .is_some_and(|n| n.save_pre_face_detail);

    let mut local_refined = false;
    let mut face_detailed = false;

    if faces_then_refine {
        if face_pass {
            let (next_images, faced) = run_face_stage(
                state,
                sink,
                prompt_id,
                resolved,
                &client,
                save_pre_face,
                images,
            )
            .await;
            images = next_images;
            face_detailed = faced;
            if state.prompt_queue.is_cancelled(prompt_id) {
                state.prompt_queue.cleanup_alias(prompt_id);
                return Ok(RunOutcome::Completed);
            }
        }
        if local_requested {
            match run_local_stage(
                state,
                sink,
                prompt_id,
                params,
                &client,
                images,
                true,
                face_detailed,
                nai_enhanced,
            )
            .await?
            {
                Some((next_images, refined)) => {
                    images = next_images;
                    local_refined = refined;
                }
                None => return Ok(RunOutcome::HandedOff),
            }
        }
    } else {
        if local_requested {
            match run_local_stage(
                state,
                sink,
                prompt_id,
                params,
                &client,
                images,
                !face_pass,
                false,
                nai_enhanced,
            )
            .await?
            {
                Some((next_images, refined)) => {
                    images = next_images;
                    local_refined = refined;
                }
                None => return Ok(RunOutcome::HandedOff),
            }
            if state.prompt_queue.is_cancelled(prompt_id) {
                state.prompt_queue.cleanup_alias(prompt_id);
                return Ok(RunOutcome::Completed);
            }
        }
        if face_pass {
            let (next_images, faced) = run_face_stage(
                state,
                sink,
                prompt_id,
                resolved,
                &client,
                save_pre_face,
                images,
            )
            .await;
            images = next_images;
            face_detailed = faced;
        }
    }

    if state.prompt_queue.is_cancelled(prompt_id) {
        state.prompt_queue.cleanup_alias(prompt_id);
        return Ok(RunOutcome::Completed);
    }

    emit_post_process_info(
        sink,
        prompt_id,
        params,
        local_refined,
        face_detailed,
        nai_enhanced,
    );
    for image in &images {
        deliver_image(sink, prompt_id, image).await;
    }

    // `node: null` is the frontend's completion signal.
    sink.emit(
        "comfyui:executing",
        serde_json::json!({ "prompt_id": prompt_id, "node": serde_json::Value::Null }),
    );
    state.prompt_queue.cleanup_alias(prompt_id);
    Ok(RunOutcome::Completed)
}

/// Run NovelAI's standalone upscaler.
///
/// Separate from the generation path rather than folded into it, because the
/// two share nothing before the request: there is no payload to build, no vibe
/// to encode and no per-step progress to relay. What they do share is the tail,
/// so the delivery, the terminal event and the queue cleanup are identical and
/// the frontend cannot tell the two apart.
async fn run_upscale(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
    client: &NovelAiClient<'_>,
) -> Result<RunOutcome, AppError> {
    let input = upscale_input(params).map_err(AppError::Other)?;

    // A single 0/1 frame. The upscaler reports no progress of its own, and
    // without one tick the frontend shows a queued prompt with no bar at all.
    sink.emit(
        "comfyui:progress",
        serde_json::json!({ "prompt_id": prompt_id, "value": 0, "max": 1, "node": "NovelAI" }),
    );

    let images = client.upscale(&input.image).await?;
    client.release();

    if state.prompt_queue.is_cancelled(prompt_id) {
        state.prompt_queue.cleanup_alias(prompt_id);
        return Ok(RunOutcome::Completed);
    }

    for image in &images {
        deliver_image(sink, prompt_id, image).await;
    }

    // `node: null` is the frontend's completion signal.
    sink.emit(
        "comfyui:executing",
        serde_json::json!({ "prompt_id": prompt_id, "node": serde_json::Value::Null }),
    );
    state.prompt_queue.cleanup_alias(prompt_id);
    Ok(RunOutcome::Completed)
}

fn decode_input_png(params: &GenerationParams, label: &str) -> Result<Vec<u8>, AppError> {
    use base64::Engine as _;
    let raw = require_input_image(params, label)?;
    let stripped = payload::strip_data_url(raw).trim();
    base64::engine::general_purpose::STANDARD
        .decode(stripped)
        .map_err(|e| AppError::Other(format!("{label} image could not be decoded: {e}")))
}

/// Run an on-demand local ComfyUI refine/upscale pass on an existing image
/// without paying NovelAI Anlas or re-running the base generation.
async fn run_on_demand_local_refine(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
) -> Result<RunOutcome, AppError> {
    let png = decode_input_png(params, "Local refine")?;
    let derived = normalize_local_refine_params(params);
    if let Some(refined) = run_local_post_process(
        state, sink, prompt_id, &derived, &png, 0, false, false, false,
    )
    .await?
    {
        emit_post_process_info(sink, prompt_id, &derived, true, false, false);
        deliver_image(sink, prompt_id, &refined).await;
        sink.emit(
            "comfyui:executing",
            serde_json::json!({ "prompt_id": prompt_id, "node": serde_json::Value::Null }),
        );
        state.prompt_queue.cleanup_alias(prompt_id);
        return Ok(RunOutcome::Completed);
    }
    Ok(RunOutcome::HandedOff)
}

/// Run an on-demand face detailing pass on an existing image using either the
/// NovelAI face detailer or the local ComfyUI face-fix chain.
async fn run_on_demand_face_detail(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
    credential: &NaiCredential,
) -> Result<RunOutcome, AppError> {
    let png = decode_input_png(params, "Face detail")?;
    let derived = normalize_face_detail_params(params);
    let uses_novelai = derived
        .novelai
        .as_ref()
        .is_none_or(|nai| nai.face_detail.uses_novelai_engine());

    if !uses_novelai {
        if let Some(refined) = run_local_post_process(
            state, sink, prompt_id, &derived, &png, 0, false, false, false,
        )
        .await?
        {
            emit_post_process_info(sink, prompt_id, &derived, false, true, false);
            deliver_image(sink, prompt_id, &refined).await;
            sink.emit(
                "comfyui:executing",
                serde_json::json!({ "prompt_id": prompt_id, "node": serde_json::Value::Null }),
            );
            state.prompt_queue.cleanup_alias(prompt_id);
            return Ok(RunOutcome::Completed);
        }
        return Ok(RunOutcome::HandedOff);
    }

    let client = NovelAiClient::new(&state.http_client, credential.as_str())?
        .cancel_when(|| state.prompt_queue.is_cancelled(prompt_id));
    sink.emit(
        "comfyui:progress",
        serde_json::json!({
            "prompt_id": prompt_id,
            "value": 0,
            "max": 1,
            "node": "NovelAI faces",
        }),
    );
    let result = face_detail::run_face_pass(state, sink, prompt_id, &derived, &client, &png).await;
    client.release();
    let composite = result?;

    if state.prompt_queue.is_cancelled(prompt_id) {
        state.prompt_queue.cleanup_alias(prompt_id);
        return Ok(RunOutcome::Completed);
    }

    if let Some(out_png) = composite {
        emit_post_process_info(sink, prompt_id, &derived, false, true, false);
        deliver_image(sink, prompt_id, &out_png).await;
    }
    sink.emit(
        "comfyui:executing",
        serde_json::json!({ "prompt_id": prompt_id, "node": serde_json::Value::Null }),
    );
    state.prompt_queue.cleanup_alias(prompt_id);
    Ok(RunOutcome::Completed)
}

/// Absolute path for a local pass model that lives in a folder that does not
/// match what it is (a split-file model in checkpoints/, or a full checkpoint
/// in diffusion_models/), so the path loaders can take over. Anything
/// correctly filed skips this entirely.
///
/// Skipped for a remote ComfyUI too, the same as the generate command: a path
/// on this machine means nothing to that server, and the file need not exist
/// here. Without `resolved_model_path` the stock loaders address the model by
/// name.
fn resolve_local_pass_model_path(
    config: &crate::config::AppConfig,
    derived: &mut GenerationParams,
) -> Result<(), AppError> {
    let Some(category) = derived.model_source_category.clone() else {
        return Ok(());
    };
    if !crate::commands::api::generation_models_are_local(config) {
        return Ok(());
    }
    let filename = if derived.use_split_model {
        derived.diffusion_model.clone().unwrap_or_default()
    } else {
        derived.checkpoint.clone()
    };
    let path = crate::commands::api::resolve_model_path(
        &config.comfyui_path,
        config.extra_model_paths.as_deref(),
        &category,
        &filename,
    )
    .ok_or_else(|| {
        AppError::Other(format!(
            "Local post-process model not found: {category}/{filename}"
        ))
    })?;
    derived.resolved_model_path = Some(path.to_string_lossy().to_string());
    Ok(())
}

/// Best-effort deletion of a temporary image uploaded into local ComfyUI's
/// `input/` directory once it is no longer needed.
pub(crate) async fn cleanup_local_comfy_input(state: &AppState, filename: &str) {
    let Some(name) = std::path::Path::new(filename)
        .file_name()
        .and_then(|s| s.to_str())
    else {
        return;
    };
    let path = {
        let cfg = state.config.read().await;
        if !crate::commands::api::generation_models_are_local(&cfg) {
            return;
        }
        let base = cfg.comfyui_path.trim();
        if base.is_empty() {
            return;
        }
        std::path::PathBuf::from(base).join("input").join(name)
    };
    let _ = tokio::fs::remove_file(path).await;
}

/// Pre-compute per-face boxes, masks, and matched character prompts/negatives
/// for ComfyUI `MooshieFaceDetailer` when running faces directly on the NovelAI
/// base image without an intervening upscale geometry change.
async fn populate_local_facefix_per_face(
    state: &Arc<AppState>,
    prompt_id: &str,
    params: &GenerationParams,
    derived: &mut GenerationParams,
    png: &[u8],
) -> Result<(), AppError> {
    if !derived.facefix_enabled || derived.upscale_enabled {
        return Ok(());
    }
    let Some(nai) = params.novelai.as_ref() else {
        return Ok(());
    };
    let face = &nai.face_detail;
    let regions = match detect::detect_regions_cancellable(
        state,
        png.to_vec(),
        &face.detector_model,
        face.threshold,
        face.max_faces,
        face.use_seg_mask,
        || state.prompt_queue.is_cancelled(prompt_id),
    )
    .await
    {
        Ok(r) => r,
        Err(err) => {
            if state.prompt_queue.is_cancelled(prompt_id) {
                return Err(err);
            }
            log::info!(
                "NovelAI {prompt_id}: local per-face preplan fell back to node detection ({err})"
            );
            return Ok(());
        }
    };
    if regions.is_empty() {
        return Ok(());
    }

    let mut base = face_detail::decode_rgba(png.to_vec()).await?;
    crate::novelai::infill::scrub_stealth_alpha_if_opaque(&mut base);
    let (image_w, image_h) = (base.width(), base.height());

    let mut regions = regions;
    regions.sort_by(|a, b| {
        b.bbox
            .confidence
            .partial_cmp(&a.bbox.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let planned: Vec<(
        crate::templates::face_detect::DetectedRegion,
        face_pass::CropPlan,
    )> = regions
        .into_iter()
        .filter_map(|region| {
            if face_pass::should_skip_large_face(
                &region.bbox,
                image_w,
                image_h,
                face.max_face_ratio,
            ) {
                return None;
            }
            let plan = face_pass::plan_crop(
                &region.bbox,
                image_w,
                image_h,
                face.padding,
                face.guide_size,
                false,
            )?;
            Some((region, plan))
        })
        .collect();
    if planned.is_empty() {
        return Ok(());
    }

    let active_chars = nai
        .characters
        .iter()
        .filter(|c| c.enabled && !c.prompt.trim().is_empty())
        .count();
    let need_tagger = face.prompt_mode.trim().eq_ignore_ascii_case("auto")
        || (active_chars > 1 && !nai.use_coords);
    let mut det_tags: Vec<Vec<String>> = Vec::with_capacity(planned.len());
    for (_, plan) in &planned {
        if state.prompt_queue.is_cancelled(prompt_id) {
            return Err(AppError::Other("Generation cancelled".into()));
        }
        if !need_tagger {
            det_tags.push(Vec::new());
            continue;
        }
        let crop = image::imageops::crop_imm(&base, plan.x, plan.y, plan.w, plan.h).to_image();
        let sent = face_detail::resize_rgba(crop, plan.req_w, plan.req_h).await?;
        let tags = face_detail::run_wd_tagger(
            state,
            image::DynamicImage::ImageRgba8(sent),
            face.tagger_threshold as f32,
        )
        .await;
        det_tags.push(tags);
    }

    let kept_regions: Vec<_> = planned.iter().map(|(r, _)| r.clone()).collect();
    let char_map = face_pass::match_characters_to_faces(
        &nai.characters,
        nai.use_coords,
        &kept_regions,
        &det_tags,
        image_w,
        image_h,
    );

    derived.facefix_per_face = kept_regions
        .iter()
        .enumerate()
        .map(|(idx, region)| {
            let matched_char = char_map.get(&idx).map(|&ci| &nai.characters[ci]);
            let char_prompt = matched_char.map(|c| prompt_syntax::from_novelai(&c.prompt));
            let (pos_prompt, _) = face_pass::build_face_prompt_for_detector(
                face,
                &derived.positive_prompt,
                char_prompt.as_deref(),
                &det_tags[idx],
                &face.detector_model,
            );
            let neg_prompt = matched_char.and_then(|c| {
                let cn = prompt_syntax::from_novelai(&c.negative_prompt);
                let trimmed = cn.trim();
                (!trimmed.is_empty()).then(|| {
                    face_pass::merge_negative_prompts(&derived.negative_prompt, Some(trimmed))
                })
            });
            crate::comfyui::types::PerFacePlan {
                box_json: format!(
                    "[{},{},{},{}]",
                    region.bbox.x1, region.bbox.y1, region.bbox.x2, region.bbox.y2
                ),
                mask_b64: if face.use_seg_mask {
                    region
                        .mask_png
                        .as_ref()
                        .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
                } else {
                    None
                },
                positive_prompt: pos_prompt,
                negative_prompt: neg_prompt,
                seed_offset: 2 + idx as u64,
            }
        })
        .collect();

    Ok(())
}

async fn prepare_local_post_process_workflow(
    state: &Arc<AppState>,
    prompt_id: &str,
    params: &GenerationParams,
    input_name: &str,
    png: &[u8],
    collect: bool,
) -> Result<serde_json::Value, AppError> {
    let mut derived = crate::templates::upscale_standalone::build_params(params, input_name)
        .ok_or_else(|| AppError::Other("Local post-process is not applicable".into()))?;
    resolve_local_pass_model_path(&*state.config.read().await, &mut derived)?;
    // A split-file model needs all three names. An unresolved companion reaches
    // ComfyUI as `clip_name: ""`, which is rejected during graph validation with
    // no mention of the model that caused it, so refuse it here where the
    // message can say which half is missing.
    if derived.use_split_model {
        let missing: Vec<&str> = [
            ("text encoder", derived.clip_model.as_deref()),
            ("VAE", derived.vae.as_deref()),
        ]
        .into_iter()
        .filter(|(_, name)| name.unwrap_or("").trim().is_empty())
        .map(|(label, _)| label)
        .collect();
        if !missing.is_empty() {
            return Err(AppError::Other(format!(
                "Local post-process model {} is a split-file model and no {} is installed for it; pick a full checkpoint or install the companion file",
                derived.checkpoint,
                missing.join(" or "),
            )));
        }
    }
    crate::comfyui::nodes::verify_kandinsky_sr_for_generation(state, None, &mut derived)
        .await
        .map_err(AppError::Other)?;
    crate::templates::validate_generation_params(&derived).map_err(AppError::Other)?;
    populate_local_facefix_per_face(state, prompt_id, params, &mut derived, png).await?;
    // What the pass will actually load. The failure modes here are all "the
    // wrong file name reached a loader", and the graph is derived rather than
    // user-authored, so the names are worth one line in the log.
    log::info!(
        "NovelAI {prompt_id}: local pass model={} split={} clip={:?} clip_type={:?} vae={:?} source_category={:?} path={:?}",
        derived.checkpoint,
        derived.use_split_model,
        derived.clip_model,
        derived.clip_type,
        derived.vae,
        derived.model_source_category,
        derived.resolved_model_path,
    );
    // Every knob the local pass reads comes from the upscale and face-fix
    // panels rather than from the NovelAI panel, so when a slider looks like it
    // did nothing this line is what says whether it reached the graph.
    log::info!(
        "NovelAI {prompt_id}: local pass upscale={} method={} model={:?} scale={} downscale={} steps={} denoise={} cfg={} sampler={}/{} tiling={} tile_size={} facefix={} facefix_steps={} facefix_denoise={} per_face={}",
        derived.upscale_enabled,
        derived.upscale_method,
        derived.upscale_model,
        derived.upscale_scale,
        derived.upscale_model_downscale_ratio,
        derived.upscale_steps,
        derived.upscale_denoise,
        derived.cfg,
        derived.sampler_name,
        derived.scheduler,
        derived.upscale_tiling || derived.use_split_model,
        derived.upscale_tile_size,
        derived.facefix_enabled,
        derived.facefix_steps,
        derived.facefix_denoise,
        derived.facefix_per_face.len(),
    );
    if collect {
        // NAI accepts PNG. Keep the intermediate lossless and avoid JXL/WebP
        // conversion followed immediately by another decode for face crops.
        derived.output_format = "png".into();
        derived.output_bit_depth = "8bit".into();
    }
    Ok(crate::templates::build_workflow(
        &derived,
        params.seed,
        false,
    ))
}

const ENHANCE_GAP: std::time::Duration = std::time::Duration::from_millis(400);

/// Run the queued NovelAI Enhance img2img pass across all generated images.
async fn run_enhance_stage(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    resolved: &GenerationParams,
    client: &NovelAiClient<'_>,
    save_pre_upscale: bool,
    images: Vec<Vec<u8>>,
) -> (Vec<Vec<u8>>, bool) {
    if images.is_empty() {
        return (images, false);
    }
    let enhance_cfg = resolved
        .novelai
        .as_ref()
        .map(|n| n.enhance.clone())
        .unwrap_or_default();
    let (strength, noise) = enhance::resolve_denoise(&enhance_cfg);
    let total = images.len();
    let mut out = Vec::with_capacity(total);
    let mut any_enhanced = false;

    for (index, img) in images.into_iter().enumerate() {
        if state.prompt_queue.is_cancelled(prompt_id) {
            out.push(img);
            continue;
        }
        if index > 0 {
            tokio::time::sleep(ENHANCE_GAP).await;
            if state.prompt_queue.is_cancelled(prompt_id) {
                out.push(img);
                continue;
            }
        }
        if save_pre_upscale {
            deliver_image(sink, prompt_id, &img).await;
        }
        let (src_w, src_h) =
            enhance::png_dimensions(&img).unwrap_or((resolved.width, resolved.height));
        let (target_w, target_h) = enhance::resolve_target_size(src_w, src_h, &enhance_cfg.scale);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&img);
        let enhance_params = enhance::build_enhance_params(
            resolved, b64, target_w, target_h, strength, noise, index,
        );
        let body = match build_request(&enhance_params) {
            Ok(body) => body,
            Err(err) => {
                log::warn!("NovelAI {prompt_id}: queued enhance request build failed ({err})");
                notify_enhance_pass(sink, prompt_id, "failed", "run_failed");
                out.push(img);
                continue;
            }
        };
        let steps = body
            .pointer("/parameters/steps")
            .and_then(|v| v.as_u64())
            .map_or(enhance_params.steps, |v| v as u32)
            .max(1);
        let node_label = if total == 1 {
            "NovelAI Enhance".to_string()
        } else {
            format!("NovelAI Enhance {}/{total}", index + 1)
        };
        sink.emit(
            "comfyui:progress",
            serde_json::json!({
                "prompt_id": prompt_id,
                "value": 0,
                "max": steps,
                "node": node_label.clone(),
            }),
        );
        let stream_res = client
            .generate_stream(&body, |event| {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return;
                }
                match event {
                    StreamEvent::Intermediate { image, step, .. } => {
                        if let Some(temp) = crate::temp_images::save(&image, "png") {
                            sink.emit(
                                "comfyui:preview",
                                serde_json::json!({
                                    "temp_filename": temp,
                                    "format": "png",
                                    "prompt_id": prompt_id,
                                }),
                            );
                        }
                        sink.emit(
                            "comfyui:progress",
                            serde_json::json!({
                                "prompt_id": prompt_id,
                                "value": (step + 1).min(steps),
                                "max": steps,
                                "node": node_label.clone(),
                            }),
                        );
                    }
                    StreamEvent::Final { .. } | StreamEvent::Error { .. } => {}
                }
            })
            .await;
        match stream_res {
            Ok(mut enhanced) if !enhanced.is_empty() => {
                out.push(enhanced.remove(0));
                any_enhanced = true;
            }
            Ok(_) => {
                log::warn!("NovelAI {prompt_id}: queued enhance returned no images");
                notify_enhance_pass(sink, prompt_id, "failed", "run_failed");
                out.push(img);
            }
            Err(err) => {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    out.push(img);
                    continue;
                }
                log::warn!("NovelAI {prompt_id}: queued enhance failed ({err})");
                notify_enhance_pass(
                    sink,
                    prompt_id,
                    "failed",
                    enhance::classify_error_reason(&err),
                );
                out.push(img);
            }
        }
    }

    (out, any_enhanced)
}

/// Run the local ComfyUI refine/face-fix stage across all generated images.
///
/// Returns `Ok(None)` when a single opaque image was handed off directly to
/// ComfyUI's websocket; otherwise collects each refined image privately and
/// returns the updated list alongside whether any image was refined.
#[allow(clippy::too_many_arguments)]
async fn run_local_stage(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
    client: &NovelAiClient<'_>,
    images: Vec<Vec<u8>>,
    allow_handoff: bool,
    prior_face_detailed: bool,
    prior_nai_enhanced: bool,
) -> Result<Option<(Vec<Vec<u8>>, bool)>, AppError> {
    if images.is_empty() {
        return Ok(Some((images, false)));
    }
    // Releasing here frees the NovelAI account lock while ComfyUI runs.
    // If a face pass runs afterwards, `NovelAiClient` re-acquires a turn.
    client.release();
    let force_collect = !allow_handoff || images.len() > 1;
    let total = images.len();
    let mut out = Vec::with_capacity(total);
    let mut any_refined = false;

    for (index, img) in images.into_iter().enumerate() {
        if state.prompt_queue.is_cancelled(prompt_id) {
            out.push(img);
            continue;
        }
        match run_local_post_process(
            state,
            sink,
            prompt_id,
            params,
            &img,
            index,
            force_collect,
            prior_face_detailed,
            prior_nai_enhanced,
        )
        .await
        {
            Ok(Some(refined)) => {
                out.push(refined);
                any_refined = true;
            }
            Ok(None) => return Ok(None),
            Err(err) => {
                log::warn!(
                    "NovelAI {prompt_id}: local post-process failed ({err}); delivering unmodified image {}/{}",
                    index + 1,
                    total
                );
                notify_local_pass(sink, prompt_id, "failed", local_pass_failure_reason(&err));
                out.push(img);
            }
        }
    }

    Ok(Some((out, any_refined)))
}

/// Run the NovelAI face detailer across all generated images.
async fn run_face_stage(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    resolved: &GenerationParams,
    client: &NovelAiClient<'_>,
    save_pre_face: bool,
    images: Vec<Vec<u8>>,
) -> (Vec<Vec<u8>>, bool) {
    let mut out = Vec::with_capacity(images.len());
    let mut any_faced = false;
    for img in images {
        if state.prompt_queue.is_cancelled(prompt_id) {
            out.push(img);
            continue;
        }
        match face_detail::run_face_pass(state, sink, prompt_id, resolved, client, &img).await {
            Ok(Some(composite)) => {
                if save_pre_face {
                    deliver_image(sink, prompt_id, &img).await;
                }
                out.push(composite);
                any_faced = true;
            }
            Ok(None) => out.push(img),
            Err(err) => {
                log::warn!(
                    "NovelAI {prompt_id}: face pass could not run ({err}); delivering the unmodified image"
                );
                face_detail::notify(sink, prompt_id, "failed", "run_failed");
                out.push(img);
            }
        }
    }
    client.release();
    (out, any_faced)
}

/// Run the local ComfyUI upscale/face-fix chain for a single image.
///
/// With `force_collect` (or transparent pixel alpha that must be restored after
/// ComfyUI's RGB `LoadImage`), collect the result privately and return `Ok(Some)`.
/// Otherwise keep the normal websocket handoff (`Ok(None)`).
///
/// Any failure falls back to the paid NovelAI image.
#[allow(clippy::too_many_arguments)]
async fn run_local_post_process(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
    png: &[u8],
    batch_index: usize,
    force_collect: bool,
    prior_face_detailed: bool,
    prior_nai_enhanced: bool,
) -> Result<Option<Vec<u8>>, AppError> {
    // Paid work first. If the user asked to keep the pre-upscale image, it is
    // delivered before the local pass is even submitted, so a crash, a GPU
    // OOM or a closed app between here and ComfyUI's output still leaves the
    // image they paid for in the gallery. When `novelai_enhance` is active,
    // `run_enhance_stage` already handled `save_pre_upscale_image`, so here we
    // check `save_pre_face_detail` instead.
    let save_before_local = if params.upscale_method == enhance::ENHANCE_UPSCALE_METHOD {
        params
            .novelai
            .as_ref()
            .is_some_and(|n| n.save_pre_face_detail)
    } else {
        params.save_pre_upscale_image
    };
    if save_before_local {
        deliver_image(sink, prompt_id, png).await;
    }

    // Preserve real alpha channels across ComfyUI's RGB `LoadImage` by bleeding
    // opaque RGB outward before upload and re-attaching scaled alpha afterwards.
    let decoded_alpha = face_detail::decode_rgba(png.to_vec()).await?;
    let (upload_png, alpha_restore) = if alpha::has_real_transparency(&decoded_alpha) {
        let orig_w = decoded_alpha.width();
        let orig_h = decoded_alpha.height();
        let (bled, orig_alpha) = tokio::task::spawn_blocking(move || {
            let (bled, orig_alpha) = alpha::bleed_rgb_into_transparent(&decoded_alpha);
            let encoded = infill::encode_infill_image_png(&bled).map_err(AppError::Other)?;
            Ok::<(Vec<u8>, Vec<u8>), AppError>((encoded, orig_alpha))
        })
        .await
        .map_err(|e| AppError::Other(format!("alpha bleed task failed: {e}")))??;
        (bled, Some((orig_alpha, orig_w, orig_h)))
    } else {
        (png.to_vec(), None)
    };

    let filename = format!("mooshie-nai-refine-{prompt_id}-{batch_index}.png");
    let upload = state
        .upload_image_from_bytes(upload_png.clone(), filename)
        .await?;
    let uploaded_name = upload.name.clone();

    let input_name = if upload.subfolder.is_empty() {
        upload.name
    } else {
        format!("{}/{}", upload.subfolder, upload.name)
    };
    let collect = force_collect || alpha_restore.is_some();

    let prepared = prepare_local_post_process_workflow(
        state,
        prompt_id,
        params,
        &input_name,
        &upload_png,
        collect,
    )
    .await;
    let workflow = match prepared {
        Ok(wf) => wf,
        Err(err) => {
            cleanup_local_comfy_input(state, &uploaded_name).await;
            return Err(err);
        }
    };

    if collect {
        let run_res = local_refine::run(state, sink, prompt_id, workflow).await;
        cleanup_local_comfy_input(state, &uploaded_name).await;
        let refined = run_res?;
        let final_png = if let Some((orig_alpha, orig_w, orig_h)) = alpha_restore {
            let refined_rgba = face_detail::decode_rgba(refined).await?;
            let reattached = tokio::task::spawn_blocking(move || {
                alpha::reattach_scaled_alpha(&refined_rgba, &orig_alpha, orig_w, orig_h)
            })
            .await
            .map_err(|e| AppError::Other(format!("alpha reattach task failed: {e}")))?;
            face_detail::encode_png(&reattached).await?
        } else {
            refined
        };
        let restored = crate::metadata::copy_png_text_chunks(png, &final_png);
        return Ok(Some(restored.unwrap_or(final_png)));
    }

    let timeout = std::time::Duration::from_secs(300);
    let (worker_id, response) = match state
        .gpu_manager
        .submit_prompt(workflow, &state.client_id, timeout)
        .await
    {
        Ok(pair) => pair,
        Err(err) => {
            cleanup_local_comfy_input(state, &uploaded_name).await;
            return Err(err);
        }
    };

    emit_post_process_info(
        sink,
        prompt_id,
        params,
        true,
        prior_face_detailed,
        prior_nai_enhanced,
    );

    // From here the ComfyUI websocket owns the prompt: it resolves the alias
    // back to `prompt_id`, finishes the queue entry and releases the worker.
    if state.bind_prompt_alias(prompt_id, &response.prompt_id) {
        // Completion or error beat the bind. The queue entry is already gone,
        // so the worker has to be released here.
        state
            .gpu_manager
            .mark_worker_error_then_idle(worker_id)
            .await;
        let alias_state = Arc::clone(state);
        let alias_pid = prompt_id.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            alias_state.prompt_queue.cleanup_alias(&alias_pid);
        });
    } else {
        state.prompt_queue.set_worker(prompt_id, worker_id);
    }
    state.broadcast_queue_positions();

    Ok(None)
}

/// Feed NovelAI PNG bytes through the existing output-image pipeline.
///
/// `process_output_image` expects a `MooshieSaveImage` binary frame: a 4-byte
/// event id followed by a 4-byte format tag. Tag 1 means "8-bit PNG follows",
/// which is exactly what NovelAI returns, so the frame is synthesised rather
/// than duplicating the temp-file, JXL and SSE-payload logic.
async fn deliver_image(sink: &EventSink, prompt_id: &str, png: &[u8]) {
    let mut frame = Vec::with_capacity(png.len() + 8);
    frame.extend_from_slice(&100u32.to_be_bytes()); // MOOSHIE_OUTPUT_IMAGE
    frame.extend_from_slice(&1u32.to_be_bytes()); // format tag: 8-bit PNG
    frame.extend_from_slice(png);

    match crate::comfyui::websocket::process_output_image(&frame).await {
        Some(img) => {
            let payload = crate::comfyui::websocket::build_sse_payload(&img, prompt_id);
            sink.emit("comfyui:output_image", payload);
        }
        None => log::warn!("NovelAI image failed to process for prompt {prompt_id}"),
    }
}

/// Fetch the subscription record backing the Anlas and Opus readouts.
pub async fn fetch_subscription(
    state: &Arc<AppState>,
    credential: &NaiCredential,
) -> Result<Subscription, AppError> {
    let client = NovelAiClient::new(&state.http_client, credential.as_str())?;
    let mut sub = client.subscription().await?;
    sub.derive_opus_allowance();

    // Log unrecognised keys so a field NovelAI adds later can be wired up from
    // an observed response rather than guessed at.
    if !sub.extra.is_empty() {
        log::debug!(
            "NovelAI subscription carried unmapped fields: {:?}",
            sub.extra.keys().collect::<Vec<_>>()
        );
    }
    Ok(sub)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_told_apart_from_other_local_pass_failures() {
        let missing = AppError::ApiError {
            status: 400,
            message: r#"{"node_errors": {"7": {"errors": [{"type": "value_not_in_list"}]}}}"#
                .into(),
        };
        assert_eq!(local_pass_failure_reason(&missing), "missing_model");
        let other = AppError::Other("CUDA out of memory".into());
        assert_eq!(local_pass_failure_reason(&other), "run_failed");
    }

    #[test]
    fn a_named_account_never_falls_back_to_the_owner_key() {
        for saved in [None, Some(" ".to_string())] {
            let result = select_credential(Some("owner-token".into()), Some("alice"), |user| {
                assert_eq!(user, "alice");
                saved
            });
            assert!(result.unwrap_err().to_string().contains("this account"));
        }
    }

    #[test]
    fn a_named_account_uses_its_own_key_even_when_the_owner_has_one() {
        let credential = select_credential(Some("owner-token".into()), Some("alice"), |user| {
            assert_eq!(user, "alice");
            Some("alice-token".into())
        })
        .unwrap();
        assert_eq!(credential.as_str(), "alice-token");
    }

    #[test]
    fn owner_requests_use_the_config_key_and_reject_missing_keys() {
        let credential = select_credential(Some("owner-token".into()), None, |_| {
            panic!("owner must not read an account's secret store")
        })
        .unwrap();
        assert_eq!(credential.as_str(), "owner-token");
        for missing in [None, Some(" ".into())] {
            assert!(select_credential(missing, None, |_| None).is_err());
        }
    }

    #[test]
    fn a_credential_does_not_print_its_secret() {
        // The credential is passed through spawned tasks and error paths; one
        // stray `{:?}` must not be enough to put a NovelAI token in the log
        // buffer, which ships to users in diagnostic exports.
        let cred = NaiCredential::new("pst-super-secret-token".to_string());
        let rendered = format!("{cred:?}");
        assert!(!rendered.contains("pst-super-secret-token"));
        assert_eq!(rendered, "NaiCredential(***)");
        // The value is still readable through the accessor.
        assert_eq!(cred.as_str(), "pst-super-secret-token");
    }

    /// Only a ComfyUI upload name gets resolved; image data of either shape
    /// passes through untouched.
    #[test]
    fn upload_names_are_told_apart_from_image_data() {
        assert!(looks_like_upload_name("img2img_input.png"));
        assert!(looks_like_upload_name(" canvas_mask.png "));
        assert!(!looks_like_upload_name(
            "data:image/png;base64,iVBORw0KGgo="
        ));
        assert!(!looks_like_upload_name("iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB"));
        assert!(!looks_like_upload_name(""));
    }

    fn png_bytes(img: &image::RgbaImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
        bytes
    }

    fn decode_png(encoded: &str) -> image::DynamicImage {
        let png = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("base64");
        assert_eq!(image::guess_format(&png).unwrap(), image::ImageFormat::Png);
        image::load_from_memory(&png).unwrap()
    }

    /// The source is fitted to the requested canvas, not the canvas to the
    /// source: the resolution belongs to the user.
    #[test]
    fn an_upload_is_fitted_to_the_request_as_a_png() {
        let src = image::RgbaImage::from_pixel(300, 200, image::Rgba([255, 0, 0, 255]));
        let encoded = encode_upload_for_novelai(&png_bytes(&src), 1216, 832, false).unwrap();
        let out = decode_png(&encoded);
        assert_eq!((out.width(), out.height()), (1216, 832));
    }

    /// A mask is quantized to NovelAI's 8x8 latent grid and stays strictly
    /// white (`255`) on black (`0`) so edges do not pick up grey halos.
    #[test]
    fn a_mask_stays_a_hard_white_on_black_selection() {
        let mut src = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 255]));
        for x in 32..64 {
            for y in 0..64 {
                src.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        let encoded = encode_upload_for_novelai(&png_bytes(&src), 128, 128, true).unwrap();
        let out = decode_png(&encoded).to_rgb8();
        assert_eq!((out.width(), out.height()), (128, 128));
        assert_eq!(out.get_pixel(0, 0).0, [0, 0, 0]);
        assert_eq!(out.get_pixel(127, 127).0, [255, 255, 255]);
        assert!(out
            .pixels()
            .all(|p| p.0.iter().all(|c| *c == 0 || *c == 255)));
    }

    #[test]
    fn encode_mask_quantizes_to_8x8_blocks_and_accepts_transparent_masks() {
        // Curved/single-pixel stroke on transparent canvas (`alpha=0` outside).
        let mut src = image::RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 0]));
        src.put_pixel(19, 27, image::Rgba([255, 50, 50, 255]));
        let encoded = encode_upload_for_novelai(&png_bytes(&src), 128, 128, true).unwrap();
        let out = decode_png(&encoded).to_rgb8();
        for y in 0..128 {
            for x in 0..128 {
                let expected = if (16..24).contains(&x) && (24..32).contains(&y) {
                    [255, 255, 255]
                } else {
                    [0, 0, 0]
                };
                assert_eq!(out.get_pixel(x, y).0, expected, "at {x},{y}");
            }
        }
    }

    /// A vibe carrying a token minted for this exact model and extraction
    /// level is the only case that costs nothing.
    #[test]
    fn a_vibe_is_re_encoded_when_its_token_no_longer_matches() {
        let good = params::NovelAiVibe {
            image: Some("png".into()),
            encoding: Some("token".into()),
            encoded_model: Some("nai-diffusion-4-5-full".into()),
            encoded_information_extracted: Some(1.0),
            information_extracted: 1.0,
            ..Default::default()
        };
        assert!(!vibe_needs_encoding(&good, "nai-diffusion-4-5-full"));

        // Switching model invalidates the token.
        assert!(vibe_needs_encoding(&good, "nai-diffusion-4-full"));

        // So does moving the extraction slider.
        let moved = params::NovelAiVibe {
            information_extracted: 0.7,
            ..good.clone()
        };
        assert!(vibe_needs_encoding(&moved, "nai-diffusion-4-5-full"));

        // A token from before these fields were tracked is treated as stale.
        let legacy = params::NovelAiVibe {
            encoded_model: None,
            encoded_information_extracted: None,
            ..good.clone()
        };
        assert!(vibe_needs_encoding(&legacy, "nai-diffusion-4-5-full"));

        // No image means nothing to re-encode from, whatever the model is.
        let token_only = params::NovelAiVibe {
            image: None,
            encoded_model: None,
            encoded_information_extracted: None,
            ..good.clone()
        };
        assert!(!vibe_needs_encoding(&token_only, "nai-diffusion-4-full"));
    }

    #[test]
    fn prompt_ids_are_namespaced_and_unique() {
        let a = new_prompt_id();
        let b = new_prompt_id();
        assert!(a.starts_with("nai-"));
        assert_ne!(a, b);
    }

    #[test]
    fn a_negative_seed_randomises_within_range() {
        for _ in 0..64 {
            let seed = resolve_seed(-1);
            assert!((0..=MAX_SEED).contains(&seed), "out of range: {seed}");
        }
    }

    #[test]
    fn dimensions_snap_onto_novelais_64px_grid() {
        assert_eq!(snap_dimension(1024), 1024);
        assert_eq!(snap_dimension(1088), 1088);
        assert_eq!(snap_dimension(832), 832);
        // An 8px-grid value from a local model rounds to the nearest legal one.
        assert_eq!(snap_dimension(1080), 1088);
        assert_eq!(snap_dimension(1352), 1344);
        // Never zero, whatever comes in.
        assert_eq!(snap_dimension(0), 64);
        assert_eq!(snap_dimension(8), 64);
    }

    #[test]
    fn an_in_range_seed_is_untouched() {
        assert_eq!(resolve_seed(0), 0);
        assert_eq!(resolve_seed(42), 42);
        assert_eq!(resolve_seed(MAX_SEED), MAX_SEED);
    }

    fn upscale_params(width: u32, height: u32, image: Option<&str>) -> GenerationParams {
        let json = serde_json::json!({
            "mode": "image_edit",
            "positive_prompt": "",
            "negative_prompt": "",
            "checkpoint": "nai-diffusion-4-5-full",
            "vae": null,
            "loras": [],
            "sampler_name": "k_euler_ancestral",
            "scheduler": "karras",
            "steps": 28,
            "cfg": 5.0,
            "seed": "1",
            "width": width,
            "height": height,
            "batch_size": 1,
            "denoise": 1.0,
            "input_image": image,
            "mask_image": null,
            "grow_mask_by": null,
            "upscale_enabled": false,
            "upscale_method": "model",
            "upscale_model": "4x-UltraSharp.pth",
            "upscale_scale": 2.0,
            "upscale_denoise": 0.18,
            "upscale_steps": 20,
            "upscale_tile_size": 1024,
            "upscale_tiling": true,
        });
        let mut params: GenerationParams = serde_json::from_value(json).expect("params");
        params.novelai = Some(params::NovelAiParams {
            model: "nai-diffusion-4-5-full".into(),
            action: UPSCALE_ACTION.into(),
            ..Default::default()
        });
        params
    }

    #[test]
    fn only_the_upscale_action_takes_the_upscaler_path() {
        let mut params = upscale_params(832, 1216, Some("png"));
        assert!(is_upscale_request(&params));

        // Every generation action, img2img included, stays on the billed path.
        for action in ["generate", "img2img", "infill"] {
            params.novelai.as_mut().unwrap().action = action.into();
            assert!(
                !is_upscale_request(&params),
                "{action} routed to the upscaler"
            );
        }

        // A local generation has no NovelAI block at all.
        params.novelai = None;
        assert!(!is_upscale_request(&params));
    }

    #[test]
    fn the_default_portrait_is_upscalable_despite_being_over_1024_on_one_side() {
        // 832x1216 is NovelAI's own portrait default and its area is under the
        // ceiling, so a per-side reading of "up to 1024x1024" would wrongly
        // reject the most common image anyone would click this on.
        let input = upscale_input(&upscale_params(832, 1216, Some("png"))).expect("upscalable");
        assert_eq!(input.width, 832);
        assert_eq!(input.height, 1216);
        assert_eq!(input.image, "png");
    }

    #[test]
    fn a_data_url_is_stripped_the_same_way_the_payload_strips_it() {
        let input = upscale_input(&upscale_params(
            512,
            512,
            Some("data:image/png;base64,abc123"),
        ))
        .expect("upscalable");
        assert_eq!(input.image, "abc123");
    }

    #[test]
    fn an_image_past_the_pixel_ceiling_is_refused_before_the_request() {
        // Rejected here rather than by NovelAI, so the user reads why instead
        // of a bare 400 from an endpoint they never chose to call.
        let err =
            upscale_input(&upscale_params(2048, 2048, Some("png"))).expect_err("over the ceiling");
        assert!(err.contains("2048x2048"), "unhelpful message: {err}");
        assert!(err.contains("Enhance"), "no alternative offered: {err}");

        // Exactly at the ceiling still goes through -- 1536x2048 is the
        // ceiling to the pixel, and is over it on one side, which is the case
        // a per-side limit would have wrongly refused.
        assert!(upscale_input(&upscale_params(1536, 2048, Some("png"))).is_ok());
    }

    #[test]
    fn an_upscale_without_an_image_is_refused() {
        assert!(upscale_input(&upscale_params(512, 512, None)).is_err());
        assert!(upscale_input(&upscale_params(512, 512, Some("   "))).is_err());
        // A size the caller could not read is the other way this arrives.
        assert!(upscale_input(&upscale_params(0, 512, Some("png"))).is_err());
    }

    #[test]
    fn preflight_checks_the_upscaler_rather_than_the_payload() {
        // An upscale carries no prompt and no sampler, so building a generation
        // payload for it would either fail on unrelated grounds or pass while
        // missing the one limit that matters.
        assert!(preflight(&upscale_params(832, 1216, Some("png"))).is_ok());
        assert!(preflight(&upscale_params(2048, 2048, Some("png"))).is_err());
    }

    #[test]
    fn an_oversized_seed_folds_instead_of_collapsing() {
        // Two distinct 63-bit seeds must not land on the same NovelAI seed just
        // because both exceed the ceiling, which is what a clamp would do.
        let a = resolve_seed(MAX_SEED + 1);
        let b = resolve_seed(MAX_SEED + 2);
        assert_eq!(a, 0);
        assert_eq!(b, 1);
        assert_ne!(a, b);
    }

    fn generate_params(width: u32, height: u32) -> GenerationParams {
        let mut params = upscale_params(width, height, None);
        params.novelai.as_mut().unwrap().action = "generate".into();
        params
    }

    #[test]
    fn a_request_inside_novelais_canvas_is_snapped_and_accepted() {
        assert_eq!(request_dimensions(832, 1216).unwrap(), (832, 1216));
        assert_eq!(request_dimensions(1080, 0).unwrap(), (1088, 64));
        // Large canvases both ways round, a long thin strip, and the
        // largest square the dimension controls offer.
        assert_eq!(request_dimensions(1536, 2048).unwrap(), (1536, 2048));
        assert_eq!(request_dimensions(2048, 1536).unwrap(), (2048, 1536));
        assert_eq!(request_dimensions(4096, 768).unwrap(), (4096, 768));
        assert_eq!(request_dimensions(2048, 2048).unwrap(), (2048, 2048));
        assert!(preflight(&generate_params(832, 1216)).is_ok());
    }

    #[test]
    fn an_oversized_request_is_refused_before_anything_is_allocated() {
        for (w, h) in [
            (200_000, 200_000),
            (4160, 64),
            (64, 4160),
            (u32::MAX, u32::MAX),
            (u32::MAX, 64),
        ] {
            let err = request_dimensions(w, h).expect_err("over the ceiling");
            assert!(err.to_string().contains(&format!("{w}x{h}")), "{err}");
            assert!(preflight(&generate_params(w, h)).is_err(), "{w}x{h}");
        }
    }

    #[test]
    fn snapping_never_overflows() {
        assert_eq!(snap_dimension(u32::MAX), u32::MAX / 64 * 64);
    }

    fn misplaced_local_model(
        mode: crate::config::ServerMode,
    ) -> Result<GenerationParams, AppError> {
        let config = crate::config::AppConfig {
            server_mode: mode,
            comfyui_path: std::env::temp_dir()
                .join("mooshie-local-pass-model-test-empty")
                .to_string_lossy()
                .to_string(),
            extra_model_paths: None,
            ..Default::default()
        };
        let mut derived = GenerationParams {
            checkpoint: "only-on-the-server.safetensors".into(),
            model_source_category: Some("diffusion_models".into()),
            ..Default::default()
        };
        resolve_local_pass_model_path(&config, &mut derived).map(|()| derived)
    }

    #[test]
    fn a_remote_server_local_pass_model_is_not_looked_up_on_this_machine() {
        let derived = misplaced_local_model(crate::config::ServerMode::Remote)
            .expect("a remote server's model need not exist here");
        assert!(
            derived.resolved_model_path.is_none(),
            "stock loaders by name"
        );
    }

    #[test]
    fn a_local_server_still_needs_the_local_pass_model_on_disk() {
        let err = misplaced_local_model(crate::config::ServerMode::AutoLaunch)
            .expect_err("missing locally");
        assert!(err
            .to_string()
            .contains("Local post-process model not found"));
    }

    #[test]
    fn novelai_outpaint_builds_padded_image_and_binary_quantized_mask() {
        use image::{DynamicImage, GenericImageView, ImageFormat, RgbaImage};
        let mut src = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            256,
            256,
            image::Rgba([20, 40, 60, 255]),
        ))
        .write_to(&mut src, ImageFormat::Png)
        .unwrap();
        let prep = build_outpaint_for_novelai(&src.into_inner(), 0, 0, 128, 128, 32, false, false)
            .unwrap();
        assert_eq!((prep.out_w, prep.out_h), (512, 256));
        assert_eq!((prep.req_w, prep.req_h), (512, 256));
        assert_eq!((prep.composite_w, prep.composite_h), (512, 256));
        assert!(prep.source_crop.is_none());
        assert_eq!(prep.padded_rgba.dimensions(), (512, 256));
        assert_eq!(prep.low_mask.dimensions(), (64, 32));
        let engine = base64::engine::general_purpose::STANDARD;
        let padded = image::load_from_memory(&engine.decode(prep.padded_b64).unwrap()).unwrap();
        let mask = image::load_from_memory(&engine.decode(prep.mask_b64).unwrap()).unwrap();
        assert_eq!(padded.dimensions(), (512, 256));
        assert_eq!(mask.dimensions(), (512, 256));
        assert_eq!(mask.get_pixel(10, 128)[0], 255);
        assert_eq!(mask.get_pixel(256, 128)[0], 0);
        assert!(mask
            .to_rgb8()
            .pixels()
            .all(|p| p.0.iter().all(|c| *c == 0 || *c == 255)));

        // Every pixel inside the newly padded regions keeps composite weight == 1.0
        // so edge-clamped padding never bleeds into outpainted areas.
        let crop = infill::FocusedCropPlan::full(prep.composite_w, prep.composite_h);
        let weights = infill::build_feather_weights_with_crop(
            &prep.low_mask,
            (prep.req_w, prep.req_h),
            prep.dilate_blocks,
            prep.feather_px,
            &crop,
            (prep.composite_w, prep.composite_h),
            prep.source_crop,
        );
        for y in 0..prep.out_h {
            for x in 0..128 {
                let w = weights[(y as usize) * (prep.out_w as usize) + (x as usize)];
                assert!(w >= 1.0 - 1e-6, "left pad weight dipped to {w} at {x},{y}");
            }
            for x in 384..512 {
                let w = weights[(y as usize) * (prep.out_w as usize) + (x as usize)];
                assert!(w >= 1.0 - 1e-6, "right pad weight dipped to {w} at {x},{y}");
            }
        }
    }

    #[test]
    fn novelai_outpaint_fits_oversized_canvas_and_composites_at_full_resolution() {
        use image::{DynamicImage, GenericImageView, ImageFormat, RgbaImage};
        let mut src = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            1664,
            2432,
            image::Rgba([20, 40, 60, 255]),
        ))
        .write_to(&mut src, ImageFormat::Png)
        .unwrap();
        let prep = build_outpaint_for_novelai(&src.into_inner(), 0, 0, 256, 256, 40, false, false)
            .unwrap();
        assert_eq!((prep.out_w, prep.out_h), (2176, 2432));
        assert_eq!((prep.req_w, prep.req_h), (1664, 1856));
        assert_eq!((prep.composite_w, prep.composite_h), (2176, 2432));
        assert_eq!(prep.padded_rgba.dimensions(), (2176, 2432));

        let engine = base64::engine::general_purpose::STANDARD;
        let padded = image::load_from_memory(&engine.decode(prep.padded_b64).unwrap()).unwrap();
        let mask = image::load_from_memory(&engine.decode(prep.mask_b64).unwrap()).unwrap();
        assert_eq!(padded.dimensions(), (1664, 1856));
        assert_eq!(mask.dimensions(), (1664, 1856));

        let crop = infill::FocusedCropPlan {
            x: 0,
            y: 0,
            w: prep.composite_w,
            h: prep.composite_h,
            req_w: prep.req_w,
            req_h: prep.req_h,
        };
        let weights = infill::build_feather_weights_with_crop(
            &prep.low_mask,
            (prep.req_w, prep.req_h),
            prep.dilate_blocks,
            prep.feather_px,
            &crop,
            (prep.composite_w, prep.composite_h),
            prep.source_crop,
        );
        for y in 0..prep.out_h {
            for x in 0..256 {
                let w = weights[(y as usize) * (prep.out_w as usize) + (x as usize)];
                assert!(w >= 1.0 - 1e-6, "left pad weight dipped to {w} at {x},{y}");
            }
            for x in 1920..2176 {
                let w = weights[(y as usize) * (prep.out_w as usize) + (x as usize)];
                assert!(w >= 1.0 - 1e-6, "right pad weight dipped to {w} at {x},{y}");
            }
        }
        assert_eq!(weights[(1200 * (prep.out_w as usize)) + 1088], 0.0);

        let returned =
            RgbaImage::from_pixel(prep.req_w, prep.req_h, image::Rgba([220, 180, 100, 255]));
        let out = infill::composite_infill_patch_with_crop(
            &prep.padded_rgba,
            &returned,
            &crop,
            &prep.low_mask,
            prep.dilate_blocks,
            prep.feather_px,
            true,
            prep.source_crop,
        );
        assert_eq!(out.dimensions(), (2176, 2432));
        assert_eq!(out.get_pixel(100, 1200).0, [220, 180, 100, 255]);
        assert_eq!(out.get_pixel(2050, 1200).0, [220, 180, 100, 255]);
        assert_eq!(out.get_pixel(1088, 1200).0, [20, 40, 60, 255]);
    }

    #[test]
    fn novelai_outpaint_max_resolution_preserves_source_aspect_without_distortion() {
        use image::{DynamicImage, ImageFormat, RgbaImage};
        // Source 1216x832 extended horizontally to 3440:1440 ratio (1988x832).
        let src_img = RgbaImage::from_fn(1216, 832, |x, y| {
            image::Rgba([((x * 13) % 251) as u8, ((y * 17) % 251) as u8, 140, 255])
        });
        let mut src_bytes = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(src_img)
            .write_to(&mut src_bytes, ImageFormat::Png)
            .unwrap();
        let prep =
            build_outpaint_for_novelai(&src_bytes.into_inner(), 0, 0, 386, 386, 40, true, false)
                .unwrap();
        assert_eq!((prep.out_w, prep.out_h), (1988, 832));
        assert_eq!((prep.req_w, prep.req_h), (2688, 1152));
        assert_eq!((prep.composite_w, prep.composite_h), (2688, 1152));
        assert!(prep.source_crop.is_none());

        // Find bounding box of mask == 0 in request coordinates: that region holds
        // the unmasked source core and must match 1216:832 aspect within 0.5%
        // (scaled uniformly by 2688/1988 = 1.3521 -> placed size 1644x1125).
        let engine = base64::engine::general_purpose::STANDARD;
        let mask = image::load_from_memory(&engine.decode(prep.mask_b64).unwrap())
            .unwrap()
            .to_luma8();
        assert_eq!(mask.dimensions(), (2688, 1152));
        // Top/bottom edge snap margins (placed_top = 13) are masked so no edge clamp
        // survives inside the 2688x1152 output.
        assert_eq!(mask.get_pixel(1344, 0).0[0], 255);
        assert_eq!(mask.get_pixel(1344, 1151).0[0], 255);
        // Center of source stays unmasked (0).
        assert_eq!(mask.get_pixel(1344, 576).0[0], 0);
    }

    #[test]
    fn novelai_outpaint_upscale_mode_composites_within_3mp_limit() {
        use image::{DynamicImage, ImageFormat, RgbaImage};
        let mut src = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            832,
            1216,
            image::Rgba([25, 50, 75, 255]),
        ))
        .write_to(&mut src, ImageFormat::Png)
        .unwrap();
        // 832 + 1036 + 1037 = 2905 x 1216 -> >3 MP, matches 3440:1440 ratio -> 2688x1152.
        let prep = build_outpaint_for_novelai(&src.into_inner(), 0, 0, 1036, 1037, 40, true, true)
            .unwrap();
        assert_eq!((prep.req_w, prep.req_h), (2688, 1152));
        assert_eq!((prep.composite_w, prep.composite_h), (2688, 1152));
        assert!(u64::from(prep.composite_w) * u64::from(prep.composite_h) <= UPSCALE_MAX_PIXELS);
        assert!(prep.source_crop.is_none());
    }

    #[test]
    fn novelai_outpaint_non_64_canvas_preserves_exact_size_and_unpadded_edges() {
        use image::{DynamicImage, ImageFormat, RgbaImage};
        let src_img = RgbaImage::from_fn(1000, 1000, |x, y| {
            image::Rgba([(x % 250) as u8, (y % 250) as u8, 88, 255])
        });
        let mut src_bytes = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(src_img.clone())
            .write_to(&mut src_bytes, ImageFormat::Png)
            .unwrap();
        let prep =
            build_outpaint_for_novelai(&src_bytes.into_inner(), 0, 0, 200, 200, 40, false, false)
                .unwrap();
        assert_eq!((prep.out_w, prep.out_h), (1400, 1000));
        assert_eq!((prep.req_w, prep.req_h), (1408, 1024));
        assert_eq!((prep.composite_w, prep.composite_h), (1400, 1000));
        assert!(prep.source_crop.is_some());

        let crop = infill::FocusedCropPlan {
            x: 0,
            y: 0,
            w: prep.composite_w,
            h: prep.composite_h,
            req_w: prep.req_w,
            req_h: prep.req_h,
        };
        let returned =
            RgbaImage::from_pixel(prep.req_w, prep.req_h, image::Rgba([240, 190, 90, 255]));
        let out = infill::composite_infill_patch_with_crop(
            &prep.padded_rgba,
            &returned,
            &crop,
            &prep.low_mask,
            prep.dilate_blocks,
            prep.feather_px,
            true,
            prep.source_crop,
        );
        assert_eq!(out.dimensions(), (1400, 1000));
        // Padded left/right get outpainted color, while untouched center & unpadded top/bottom keep src pixels.
        assert_eq!(out.get_pixel(50, 500).0, [240, 190, 90, 255]);
        assert_eq!(out.get_pixel(1350, 500).0, [240, 190, 90, 255]);
        assert_eq!(out.get_pixel(700, 0), src_img.get_pixel(500, 0));
        assert_eq!(out.get_pixel(700, 999), src_img.get_pixel(500, 999));
    }

    #[test]
    fn on_demand_local_refine_and_face_detail_preflight_and_key_requirements() {
        let mut p = upscale_params(832, 1216, Some("png"));
        p.positive_prompt.clear();
        p.upscale_method = "model".into();
        p.upscale_denoise = 0.0;
        {
            let nai = p.novelai.as_mut().unwrap();
            nai.action = LOCAL_REFINE_ACTION.into();
            nai.local_checkpoint = None;
        }
        assert!(!requires_api_key(&p));
        assert!(preflight(&p).is_ok());

        // Non-zero denoise without SeedVR2 needs a local checkpoint.
        p.upscale_denoise = 0.35;
        assert!(preflight(&p).is_err());
        p.novelai.as_mut().unwrap().local_checkpoint = Some("illustrious.safetensors".into());
        assert!(preflight(&p).is_ok());

        // SeedVR2 and Kandinsky ImageSR 2.0 are checkpoint-free too.
        p.novelai.as_mut().unwrap().local_checkpoint = None;
        p.upscale_method = "seedvr2".into();
        assert!(preflight(&p).is_ok());
        p.upscale_method = "kandinsky_sr".into();
        assert!(preflight(&p).is_ok());

        // Face detail with local engine needs no NovelAI API key, needs local_checkpoint.
        {
            let nai = p.novelai.as_mut().unwrap();
            nai.action = FACE_DETAIL_ACTION.into();
            nai.face_detail.detailer_engine = "local".into();
            nai.local_checkpoint = None;
        }
        assert!(!requires_api_key(&p));
        assert!(preflight(&p).is_err());
        p.novelai.as_mut().unwrap().local_checkpoint = Some("illustrious.safetensors".into());
        assert!(preflight(&p).is_ok());

        // Face detail with NovelAI engine requires API key + known NAI model, allows blank prompt.
        p.novelai.as_mut().unwrap().face_detail.detailer_engine = "novelai".into();
        assert!(requires_api_key(&p));
        assert!(preflight(&p).is_ok());
    }
}
