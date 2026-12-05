//! The NovelAI face detailer: detect locally, repaint on NovelAI, composite in
//! Rust.
//!
//! This module is the orchestration half of the feature. Everything it decides
//! -- crop geometry, the free-window fit, the face prompt, the feathered blend
//! -- lives in [`face_pass`], which has no I/O and is unit tested on its own.
//! What is here is the ordering, the network calls and the degradations.
//!
//! Why img2img on a Rust-side crop rather than NovelAI infill: infill switches
//! to the model's inpainting variant, and V5 Curated has none of its own, so a
//! masked face pass would be painted by a different model than the image it is
//! fixing. Cropping locally and blending locally keeps the face repaint on the
//! selected NovelAI model, even after a local refiner pass.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use image::{DynamicImage, RgbaImage};

use crate::comfyui::types::GenerationParams;
use crate::error::AppError;
use crate::novelai::client::NovelAiClient;
use crate::novelai::face_pass::{self, CropPlan};
use crate::novelai::params::NovelAiFaceDetail;
use crate::novelai::{build_request, detect, EventSink, StreamEvent};
use crate::state::AppState;

/// Pause between face requests.
///
/// NovelAI rate limits per account, and a face pass fires N requests back to
/// back immediately after the base render, which is the worst possible moment
/// to sprint.
const FACE_GAP: Duration = Duration::from_millis(400);

/// Tell the frontend that the face pass did not do what the panel promised.
///
/// Everything this feature can get wrong is deliberately non-fatal: the base
/// image is already paid for, so a failed or skipped pass still delivers it.
/// That leaves the logs as the only trace, which is indistinguishable from the
/// pass having worked silently, so each of those paths also raises a notice.
/// `reason` is a locale-key suffix, not a sentence.
pub fn notify(sink: &EventSink, prompt_id: &str, status: &str, reason: &str) {
    sink.emit(
        "novelai:face_pass",
        serde_json::json!({
            "prompt_id": prompt_id,
            "status": status,
            "reason": reason,
        }),
    );
}

/// Repaint every detected face on `png` through NovelAI.
///
/// `Ok(None)` means nothing changed and the caller should deliver the original
/// bytes: the pass is off, the detector found no faces, or every face was
/// skipped. `Err` means the pass could not run at all; the caller has already
/// paid for the base image, so it treats that as a warning and delivers the
/// image untouched rather than failing the generation.
pub async fn run_face_pass(
    state: &Arc<AppState>,
    sink: &EventSink,
    prompt_id: &str,
    params: &GenerationParams,
    client: &NovelAiClient<'_>,
    png: &[u8],
) -> Result<Option<Vec<u8>>, AppError> {
    let Some(nai) = params.novelai.as_ref() else {
        return Ok(None);
    };
    let detail = nai.face_detail.clone();
    if !detail.enabled || !detail.uses_novelai_engine() {
        return Ok(None);
    }

    // Release the NovelAI account lock while running local YOLO + WD tagger so
    // queued NovelAI jobs do not stall waiting on local GPU detection. The
    // client automatically re-acquires a turn when sending crop requests.
    client.release();

    let regions = detect::detect_regions_cancellable(
        state,
        png.to_vec(),
        &detail.detector_model,
        detail.threshold,
        detail.max_faces,
        detail.use_seg_mask,
        || state.prompt_queue.is_cancelled(prompt_id),
    )
    .await?;
    if regions.is_empty() {
        log::info!("NovelAI {prompt_id}: face pass found no faces");
        notify(sink, prompt_id, "skipped", "no_faces");
        return Ok(None);
    }

    let mut base = decode_rgba(png.to_vec()).await?;
    crate::novelai::infill::scrub_stealth_alpha_if_opaque(&mut base);
    let has_alpha = crate::novelai::alpha::has_real_transparency(&base);
    let (image_w, image_h) = (base.width(), base.height());

    // Strongest first, and each crop is taken from the running composite, so
    // overlapping detections see the already-repainted neighbour rather than
    // the original artefact.
    let mut regions = regions;
    regions.sort_by(|a, b| {
        b.bbox
            .confidence
            .partial_cmp(&a.bbox.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let planned: Vec<(crate::templates::face_detect::DetectedRegion, CropPlan)> = regions
        .into_iter()
        .filter_map(|region| {
            if face_pass::should_skip_large_face(
                &region.bbox,
                image_w,
                image_h,
                detail.max_face_ratio,
            ) {
                return None;
            }
            let plan = face_pass::plan_crop(
                &region.bbox,
                image_w,
                image_h,
                detail.padding,
                detail.guide_size,
                detail.fits_free_window(),
            )?;
            Some((region, plan))
        })
        .collect();
    if planned.is_empty() {
        log::info!("NovelAI {prompt_id}: all detected faces were skipped by size/geometry guards");
        notify(sink, prompt_id, "skipped", "nothing_painted");
        return Ok(None);
    }

    let active_chars = nai
        .characters
        .iter()
        .filter(|c| c.enabled && !c.prompt.trim().is_empty())
        .count();
    let use_infill = detail.repaint_mode.eq_ignore_ascii_case("infill")
        && supports_native_infill(&params.checkpoint);
    if detail.repaint_mode.eq_ignore_ascii_case("infill")
        && !supports_native_infill(&params.checkpoint)
    {
        log::info!(
            "NovelAI {prompt_id}: face detail infill requested on '{}', which lacks native inpainting; falling back to img2img",
            params.checkpoint
        );
    }
    let needs_upfront_tags = active_chars > 1 && !nai.use_coords;
    let mut pre_tags: Vec<Vec<String>> = Vec::new();
    if needs_upfront_tags {
        pre_tags.reserve(planned.len());
        for (_, plan) in &planned {
            if state.prompt_queue.is_cancelled(prompt_id) {
                return Ok(None);
            }
            let crop = image::imageops::crop_imm(&base, plan.x, plan.y, plan.w, plan.h).to_image();
            let crop_opaque = if has_alpha {
                crate::novelai::alpha::bleed_rgb_into_transparent(&crop).0
            } else {
                crop
            };
            let sent = resize_rgba(crop_opaque, plan.req_w, plan.req_h).await?;
            let tags = run_wd_tagger(
                state,
                DynamicImage::ImageRgba8(sent),
                detail.tagger_threshold as f32,
            )
            .await;
            pre_tags.push(tags);
        }
    }

    let kept_regions: Vec<_> = planned.iter().map(|(r, _)| r.clone()).collect();
    let char_map = face_pass::match_characters_to_faces(
        &nai.characters,
        nai.use_coords,
        &kept_regions,
        &pre_tags,
        image_w,
        image_h,
    );

    let total = planned.len();
    let steps = effective_crop_steps(params, &detail);
    let max_progress = (total as u32).saturating_mul(steps);
    let mut painted = 0usize;
    let mut failure: Option<&'static str> = None;

    for (index, (region, plan)) in planned.iter().enumerate() {
        if state.prompt_queue.is_cancelled(prompt_id) {
            break;
        }
        let crop = image::imageops::crop_imm(&base, plan.x, plan.y, plan.w, plan.h).to_image();
        let crop_opaque = if has_alpha {
            crate::novelai::alpha::bleed_rgb_into_transparent(&crop).0
        } else {
            crop
        };
        let sent = match resize_rgba(crop_opaque, plan.req_w, plan.req_h).await {
            Ok(img) => img,
            Err(err) => {
                log::warn!("NovelAI {prompt_id}: face crop failed ({err})");
                failure = Some("readback_failed");
                break;
            }
        };
        let tags = if let Some(cached) = pre_tags.get(index) {
            cached.clone()
        } else {
            tagger_tags(state, DynamicImage::ImageRgba8(sent.clone()), &detail).await
        };
        let matched_char = char_map.get(&index).map(|&ci| &nai.characters[ci]);
        // The tag extraction reads ComfyUI weight syntax, and both the scene
        // prompt and character prompts may hold NovelAI's. What it keeps goes
        // back through `to_novelai` when the face request is built.
        let scene_prompt = super::prompt_syntax::from_novelai(&params.positive_prompt);
        let char_prompt = matched_char.map(|c| super::prompt_syntax::from_novelai(&c.prompt));
        let (prompt, tier) = face_pass::build_face_prompt_for_detector(
            &detail,
            &scene_prompt,
            char_prompt.as_deref(),
            &tags,
            &detail.detector_model,
        );
        log::info!(
            "NovelAI {prompt_id}: face {}/{total} {}x{} -> {}x{}, prompt {:?}",
            index + 1,
            plan.w,
            plan.h,
            plan.req_w,
            plan.req_h,
            tier
        );
        let others: Vec<&_> = kept_regions
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != index)
            .map(|(_, r)| r)
            .collect();
        let needs_seg_alpha = (detail.use_seg_mask && region.mask_png.is_some()) || use_infill;
        let yolo_alpha = if needs_seg_alpha {
            Some(crate::novelai::char_pr_pass::build_yolo_mask_alpha(
                plan,
                region,
                &others,
                detail.feather,
            ))
        } else {
            None
        };
        let infill_mask_b64 = if use_infill {
            yolo_alpha
                .as_deref()
                .and_then(|alpha| encode_infill_mask_b64(plan, alpha))
        } else {
            None
        };
        let mask_alpha = if detail.use_seg_mask && region.mask_png.is_some() {
            yolo_alpha
        } else {
            None
        };

        let node = format!("NovelAI face {}/{total}", index + 1);
        let done_before = index as u32 * steps;
        sink.emit(
            "comfyui:progress",
            serde_json::json!({
                "prompt_id": prompt_id, "value": done_before, "max": max_progress, "node": node,
            }),
        );
        let encoded = match encode_rgb_png(&sent).await {
            Ok(bytes) => base64::engine::general_purpose::STANDARD.encode(&bytes),
            Err(err) => {
                log::warn!("NovelAI {prompt_id}: crop encode failed ({err})");
                failure = Some("request_rejected");
                break;
            }
        };
        let char_negative = matched_char
            .map(|c| super::prompt_syntax::from_novelai(&c.negative_prompt))
            .filter(|s| !s.trim().is_empty());
        let crop_params = crop_request_full(
            params,
            plan,
            &prompt,
            encoded,
            infill_mask_b64,
            index,
            char_negative.as_deref(),
        );
        let body = match build_request(&crop_params) {
            Ok(body) => body,
            Err(err) => {
                log::warn!("NovelAI {prompt_id}: face request rejected ({err})");
                failure = Some("request_rejected");
                break;
            }
        };
        let req_steps = body
            .pointer("/parameters/steps")
            .and_then(|v| v.as_u64())
            .map_or(steps, |v| v as u32)
            .max(1);
        if index > 0 {
            tokio::time::sleep(FACE_GAP).await;
        }
        if state.prompt_queue.is_cancelled(prompt_id) {
            break;
        }
        // Streaming rather than the plain endpoint: it costs the same and it
        // is the only way the crop shows up in the lightbox while it renders.
        // A 429 is retried with backoff inside the client.
        let images = match client
            .generate_stream(&body, |event| {
                if state.prompt_queue.is_cancelled(prompt_id) {
                    return;
                }
                let StreamEvent::Intermediate { image, step, .. } = event else {
                    return;
                };
                if let Some(temp) = crate::temp_images::save(&image, "png") {
                    sink.emit(
                        "comfyui:preview",
                        serde_json::json!({
                            "temp_filename": temp, "format": "png", "prompt_id": prompt_id,
                        }),
                    );
                }
                sink.emit(
                    "comfyui:progress",
                    serde_json::json!({
                        "prompt_id": prompt_id, "value": done_before + (step + 1).min(req_steps),
                        "max": max_progress, "node": node,
                    }),
                );
            })
            .await
        {
            Ok(images) => images,
            Err(err) => {
                log::warn!("NovelAI {prompt_id}: {node} failed ({err}); keeping completed work");
                failure = Some("generate_failed");
                break;
            }
        };
        if state.prompt_queue.is_cancelled(prompt_id) {
            break;
        }
        let Some(result) = images.into_iter().next() else {
            failure = Some("empty_result");
            break;
        };
        let patch = match decode_and_fit(result, plan.w, plan.h).await {
            Ok(patch) => patch,
            Err(err) => {
                log::warn!("NovelAI {prompt_id}: {node} readback failed ({err})");
                failure = Some("readback_failed");
                break;
            }
        };
        face_pass::composite_face_masked(
            &mut base,
            &patch,
            plan,
            mask_alpha.as_deref(),
            detail.feather,
            detail.color_match,
        );
        painted += 1;
    }

    if state.prompt_queue.is_cancelled(prompt_id) {
        return Ok(None);
    }
    if let Some(reason) = failure {
        let status = if painted > 0 { "partial" } else { "failed" };
        notify(sink, prompt_id, status, reason);
    } else if painted == 0 {
        notify(sink, prompt_id, "skipped", "nothing_painted");
    }

    if painted == 0 {
        return Ok(None);
    }

    sink.emit(
        "comfyui:progress",
        serde_json::json!({
            "prompt_id": prompt_id,
            "value": max_progress,
            "max": max_progress,
            "node": "NovelAI faces",
        }),
    );

    let composite = encode_png(&base).await?;
    // The re-encode above dropped NovelAI's own text chunks, and those are what
    // novelai.net reads when the file is dragged back onto it. Splicing the
    // originals into the composite keeps the delivered image describing the
    // generation it came from, and keeps `save_to_gallery_inner` writing those
    // bytes verbatim instead of embedding a `parameters` chunk NovelAI ignores.
    let restored = crate::metadata::copy_png_text_chunks(png, &composite);
    Ok(Some(restored.unwrap_or(composite)))
}

/// The seed for face `index`, offset from the (already resolved, so
/// non-negative) generation seed.
///
/// NovelAI's seed is a uint32, so the offset wraps modulo `MAX_SEED + 1`
/// exactly as `resolve_seed` folds, instead of stepping past `MAX_SEED` on a
/// seed near the top of the range and being rejected.
pub(super) fn face_seed(seed: i64, index: usize) -> i64 {
    let modulus = crate::novelai::MAX_SEED + 1;
    let offset = (2 + index as i64).rem_euclid(modulus);
    (seed.rem_euclid(modulus) + offset) % modulus
}

/// Whether `checkpoint` has a native inpainting model of its own.
///
/// V5 Curated currently substitutes V4.5 Curated for `infill`, so face
/// crops stay on native `img2img` rather than changing model family mid-pass.
fn supports_native_infill(checkpoint: &str) -> bool {
    crate::novelai::models::find(checkpoint).is_some_and(|m| {
        m.inpainting_id
            .is_some_and(|id| id != crate::novelai::models::V45_CURATED_INPAINTING.id)
    })
}

/// Convert crop-space alpha weights (`plan.w * plan.h`) into an 8x8-latent
/// aligned binary PNG mask encoded as base64 for NovelAI `infill`.
fn encode_infill_mask_b64(plan: &CropPlan, mask_alpha: &[f32]) -> Option<String> {
    let w = plan.w as usize;
    let h = plan.h as usize;
    if w == 0 || h == 0 || mask_alpha.len() != w * h {
        return None;
    }
    let mut gray = image::GrayImage::new(plan.w, plan.h);
    for (idx, p) in gray.pixels_mut().enumerate() {
        p.0[0] = if mask_alpha[idx] >= 0.35 { 255 } else { 0 };
    }
    let (_, full_mask) =
        crate::novelai::infill::quantize_mask_to_latent_grid(&gray, plan.req_w, plan.req_h);
    if !crate::novelai::infill::mask_has_selection(&full_mask) {
        return None;
    }
    let png = crate::novelai::infill::encode_binary_mask_png(&full_mask).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(&png))
}

/// Retain only enabled Character references, stripping outfit-only and
/// style-only cues so costume/scene details do not overwrite the face crop.
fn retain_character_references(
    refs: Vec<crate::novelai::params::NovelAiDirectorReference>,
) -> Vec<crate::novelai::params::NovelAiDirectorReference> {
    refs.into_iter()
        .filter_map(|mut r| {
            if !r.enabled || r.image.trim().is_empty() {
                return None;
            }
            let normalized = match r.description.as_str() {
                "character" | "character_mainoutfit" => "character",
                "character&style" | "character&style_anyoutfit" => "character&style",
                _ => return None,
            };
            r.description = normalized.to_string();
            Some(r)
        })
        .collect()
}

/// The request for one face crop.
///
/// Split out and pure so the things that must *not* survive into a face
/// request can be asserted on: the character array, `use_coords`, the batch
/// and the scene prompt. A character box that reached a face crop would place
/// a second character inside it, and `use_coords` would move the one face
/// there is off-centre.
fn crop_request_full(
    params: &GenerationParams,
    plan: &CropPlan,
    prompt: &str,
    image: String,
    mask_b64: Option<String>,
    index: usize,
    character_negative: Option<&str>,
) -> GenerationParams {
    let mut out = params.clone();
    let detail = out
        .novelai
        .as_ref()
        .map(|nai| nai.face_detail.clone())
        .unwrap_or_default();

    out.positive_prompt = prompt.to_string();
    if let Some(extra) = character_negative.map(str::trim).filter(|s| !s.is_empty()) {
        let base_neg = super::prompt_syntax::from_novelai(&out.negative_prompt);
        out.negative_prompt = face_pass::merge_negative_prompts(&base_neg, Some(extra));
    }
    out.width = plan.req_w;
    out.height = plan.req_h;
    out.batch_size = 1;
    // Above 28 steps the crop leaves the Opus free window, so a pass the panel
    // called free would quietly start billing. Under `allow_paid` the user has
    // said they are spending anyway.
    out.steps = crop_steps(&detail);
    // A negative seed means "randomise", and every face should stay random in
    // that case rather than collapsing onto a fixed low number.
    out.seed = if params.seed < 0 {
        params.seed
    } else {
        face_seed(params.seed, index)
    };
    out.input_image = Some(image);

    let wants_infill = detail.repaint_mode.eq_ignore_ascii_case("infill")
        && supports_native_infill(&out.checkpoint);
    let active_mask = if wants_infill { mask_b64 } else { None };
    let infill_active = active_mask.is_some();
    out.mask_image = active_mask;

    if let Some(nai) = out.novelai.as_mut() {
        nai.action = if infill_active { "infill" } else { "img2img" }.to_string();
        nai.effort = if detail
            .effort
            .trim()
            .eq_ignore_ascii_case(crate::novelai::models::EFFORT_MEDIUM)
        {
            crate::novelai::models::EFFORT_MEDIUM
        } else {
            crate::novelai::models::EFFORT_HIGH
        }
        .to_string();
        if detail.disable_variety_plus {
            nai.variety_plus = false;
        }
        nai.strength = detail.strength;
        if infill_active {
            nai.inpaint_strength = detail.strength;
            nai.add_original_image = true;
        }
        // The crop is a real image, not a blank canvas: added noise only fights
        // the structure the pass is meant to preserve.
        nai.noise = 0.0;
        nai.characters = Vec::new();
        nai.use_coords = false;
        // Vibe refs belong to the full scene composition; Character Precise Refs
        // are optionally preserved (character-only, stripped of outfit tags).
        nai.vibes.clear();
        if detail.keep_character_reference {
            let kept = std::mem::take(&mut nai.director_references);
            nai.director_references = retain_character_references(kept);
        } else {
            nai.director_references.clear();
        }
        // Nothing downstream of the face pass runs a second time.
        nai.local_post_process = false;
        nai.face_detail = Default::default();
        nai.multi_char_pr = Default::default();
    }
    out
}

#[cfg(test)]
fn crop_request_with_negative(
    params: &GenerationParams,
    plan: &CropPlan,
    prompt: &str,
    image: String,
    index: usize,
    character_negative: Option<&str>,
) -> GenerationParams {
    crop_request_full(params, plan, prompt, image, None, index, character_negative)
}

#[cfg(test)]
fn crop_request(
    params: &GenerationParams,
    plan: &CropPlan,
    prompt: &str,
    image: String,
    index: usize,
) -> GenerationParams {
    crop_request_with_negative(params, plan, prompt, image, index, None)
}

/// Steps one crop request will run, after the free-window clamp and Medium effort.
fn effective_crop_steps(params: &GenerationParams, detail: &NovelAiFaceDetail) -> u32 {
    if detail
        .effort
        .trim()
        .eq_ignore_ascii_case(crate::novelai::models::EFFORT_MEDIUM)
    {
        if let Some(model) = crate::novelai::models::find(&params.checkpoint) {
            let infill_ok = detail.repaint_mode.eq_ignore_ascii_case("infill")
                && supports_native_infill(&params.checkpoint);
            let effective_model = crate::novelai::models::effective_for_action(
                model,
                if infill_ok { "infill" } else { "img2img" },
            );
            let has_char_ref = detail.keep_character_reference
                && (!infill_ok || effective_model.precise_reference_inpainting)
                && params.novelai.as_ref().is_some_and(|n| {
                    n.director_references.iter().any(|r| {
                        r.enabled
                            && !r.image.trim().is_empty()
                            && matches!(
                                r.description.as_str(),
                                "character"
                                    | "character_mainoutfit"
                                    | "character&style"
                                    | "character&style_anyoutfit"
                            )
                    })
                });
            if crate::novelai::models::uses_medium_effort(effective_model, &detail.effort)
                && !has_char_ref
            {
                return crate::novelai::models::MEDIUM_EFFORT_STEPS;
            }
        }
    }
    crop_steps(detail)
}

/// Steps one crop request will run, after the free-window clamp.
///
/// Shared with [`crop_request`] so the progress bar is scaled by the same
/// number the request is actually sent with.
fn crop_steps(detail: &NovelAiFaceDetail) -> u32 {
    if detail.fits_free_window() {
        detail.steps.min(face_pass::FREE_STEPS).max(1)
    } else {
        detail.steps.max(1)
    }
}

/// Run the WD tagger on a crop, or return nothing if it cannot run.
///
/// Nothing here can download: the interrogator's fetch helpers need an
/// `AppHandle` and this module compiles into the server build too. A missing
/// model or ORT runtime is therefore a degradation, not an error -- the prompt
/// falls back down [`face_pass::build_face_prompt`]'s chain, and the panel is
/// where the download is offered.
async fn tagger_tags(
    state: &Arc<AppState>,
    img: DynamicImage,
    detail: &crate::novelai::params::NovelAiFaceDetail,
) -> Vec<String> {
    if !detail.prompt_mode.trim().eq_ignore_ascii_case("auto") {
        return Vec::new();
    }
    run_wd_tagger(state, img, detail.tagger_threshold as f32).await
}

fn pick_runnable_tagger(
    configured_id: &str,
    root_dir: &std::path::Path,
    custom_models: &[crate::config::CustomInterrogatorModel],
    venv_path: &str,
) -> Option<(String, std::path::PathBuf)> {
    let has_ort = crate::interrogator::is_ort_library_present_at(root_dir);
    let has_venv = !venv_path.trim().is_empty() && std::path::Path::new(venv_path).exists();

    let mut candidates: Vec<&str> = Vec::new();
    if !configured_id.trim().is_empty() && configured_id != crate::kaloscope::MODEL_ID {
        candidates.push(configured_id);
    }
    for info in crate::interrogator::INTERROGATOR_MODELS {
        if info.id != configured_id && info.id != crate::kaloscope::MODEL_ID {
            candidates.push(info.id);
        }
    }
    for custom in custom_models {
        if custom.id != configured_id && custom.id != crate::kaloscope::MODEL_ID {
            candidates.push(custom.id.as_str());
        }
    }

    for id in candidates {
        let Ok(model_dir) = crate::interrogator::resolve_model_dir(id, root_dir, custom_models)
        else {
            continue;
        };
        if !crate::interrogator::is_model_id_downloaded_at(id, &model_dir) {
            continue;
        }
        let needs_python = crate::interrogator::find_model(id)
            .map(|m| m.family.is_python())
            .unwrap_or(false);
        if needs_python {
            if !has_venv {
                continue;
            }
        } else if !has_ort {
            continue;
        }
        return Some((id.to_string(), model_dir));
    }
    None
}

/// Run the configured local tagger (ONNX or Python) on `img`, falling back across
/// any installed runnable tagger model or returning an empty vector if none can run.
pub(super) async fn run_wd_tagger(
    state: &Arc<AppState>,
    img: DynamicImage,
    general_threshold: f32,
) -> Vec<String> {
    let (model_id, custom_models, character_threshold, venv_path) = {
        let config = state.config.read().await;
        (
            config.interrogator_model.clone(),
            config.interrogator_custom_models.clone(),
            config.interrogator_character_threshold,
            config.venv_path.clone(),
        )
    };
    let root_dir = {
        let guard = state.interrogator.read().await;
        guard.root_dir()
    };

    let Some((picked_id, model_dir)) =
        pick_runnable_tagger(&model_id, &root_dir, &custom_models, &venv_path)
    else {
        log::info!("NovelAI pass: tagger unavailable, falling back without tagger");
        return Vec::new();
    };
    if picked_id != model_id {
        log::info!(
            "NovelAI pass: configured tagger '{model_id}' not runnable, using '{picked_id}'"
        );
    }

    let state_clone = Arc::clone(state);
    let thresholds = crate::interrogator::CategoryThresholds {
        general: general_threshold,
        character: character_threshold,
        copyright: 0.5,
        artist: 0.5,
        meta: general_threshold,
        rating: 0.0,
    };
    let result = tokio::task::spawn_blocking(
        move || -> Result<crate::interrogator::InterrogationResult, AppError> {
            let mut png_bytes = Vec::new();
            img.write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .map_err(|e| AppError::Other(format!("tagger PNG encode failed: {e}")))?;
            crate::interrogator_ops::run_hybrid_interrogation_blocking(
                &state_clone,
                &venv_path,
                &picked_id,
                model_dir,
                &png_bytes,
                thresholds,
                None,
                0,
            )
        },
    )
    .await;

    match result {
        Ok(Ok(tags)) => tags
            .character_tags
            .into_iter()
            .chain(tags.general_tags)
            .map(|t| t.name)
            .collect(),
        Ok(Err(err)) => {
            log::warn!("NovelAI pass: tagger failed ({err})");
            Vec::new()
        }
        Err(err) => {
            log::warn!("NovelAI pass: tagger panicked ({err})");
            Vec::new()
        }
    }
}

pub(super) async fn decode_rgba(bytes: Vec<u8>) -> Result<RgbaImage, AppError> {
    tokio::task::spawn_blocking(move || {
        image::load_from_memory(&bytes)
            .map(|img| img.to_rgba8())
            .map_err(|e| AppError::Other(format!("could not decode the image: {e}")))
    })
    .await
    .map_err(|e| AppError::Other(format!("image decode task failed: {e}")))?
}

pub(super) async fn resize_rgba(
    img: RgbaImage,
    width: u32,
    height: u32,
) -> Result<RgbaImage, AppError> {
    tokio::task::spawn_blocking(move || {
        if img.width() == width && img.height() == height {
            return img;
        }
        image::imageops::resize(&img, width, height, image::imageops::FilterType::Lanczos3)
    })
    .await
    .map_err(|e| AppError::Other(format!("image resize task failed: {e}")))
}

pub(super) async fn decode_and_fit(
    bytes: Vec<u8>,
    width: u32,
    height: u32,
) -> Result<RgbaImage, AppError> {
    let decoded = decode_rgba(bytes).await?;
    resize_rgba(decoded, width, height).await
}

pub(super) async fn encode_rgb_png(img: &RgbaImage) -> Result<Vec<u8>, AppError> {
    let img = img.clone();
    tokio::task::spawn_blocking(move || {
        crate::novelai::infill::encode_infill_image_png(&img).map_err(AppError::Other)
    })
    .await
    .map_err(|e| AppError::Other(format!("RGB PNG encode task failed: {e}")))?
}

pub(super) async fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, AppError> {
    let img = img.clone();
    tokio::task::spawn_blocking(move || {
        let mut buf = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .map_err(|e| AppError::Other(format!("could not encode the image as PNG: {e}")))?;
        Ok(buf)
    })
    .await
    .map_err(|e| AppError::Other(format!("image encode task failed: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::novelai::params::{NovelAiCharacter, NovelAiParams};

    fn plan() -> CropPlan {
        CropPlan {
            x: 100,
            y: 120,
            w: 300,
            h: 300,
            req_w: 1024,
            req_h: 1024,
        }
    }

    fn params() -> GenerationParams {
        let mut nai = NovelAiParams {
            model: "nai-diffusion-4-5-full".into(),
            action: "generate".into(),
            ..Default::default()
        };
        nai.strength = 0.7;
        nai.noise = 0.2;
        nai.use_coords = true;
        nai.local_post_process = true;
        nai.characters = vec![NovelAiCharacter {
            prompt: "1girl, blue hair".into(),
            enabled: true,
            ..Default::default()
        }];
        nai.face_detail.enabled = true;
        nai.face_detail.strength = 0.35;
        nai.face_detail.steps = 40;

        GenerationParams {
            positive_prompt: "1girl, full body, standing, cowboy shot".into(),
            checkpoint: "nai-diffusion-4-5-full".into(),
            width: 832,
            height: 1216,
            steps: 23,
            batch_size: 4,
            seed: 1000,
            novelai: Some(nai),
            ..Default::default()
        }
    }

    #[test]
    fn the_crop_request_carries_no_characters_and_no_coords() {
        let out = crop_request(&params(), &plan(), "portrait, close-up", "AAAA".into(), 0);
        let nai = out.novelai.expect("nai block");
        assert!(nai.characters.is_empty());
        assert!(!nai.use_coords);
        assert_eq!(nai.action, "img2img");
    }

    #[test]
    fn the_crop_request_never_carries_the_scene_prompt() {
        let out = crop_request(&params(), &plan(), "portrait, close-up", "AAAA".into(), 0);
        assert_eq!(out.positive_prompt, "portrait, close-up");
        assert!(!out.positive_prompt.contains("full body"));
    }

    #[test]
    fn the_crop_request_is_a_single_image_at_the_planned_size() {
        let out = crop_request(&params(), &plan(), "portrait", "AAAA".into(), 0);
        assert_eq!(out.batch_size, 1);
        assert_eq!((out.width, out.height), (1024, 1024));
        assert_eq!(out.input_image.as_deref(), Some("AAAA"));
        assert!(out.mask_image.is_none());
    }

    #[test]
    fn oversized_face_requests_are_capped_and_never_recurse() {
        let mut params = params();
        let detail = &mut params.novelai.as_mut().unwrap().face_detail;
        detail.guide_size = 2048;
        detail.anlas_policy = "allow_paid".into();
        let face = crate::templates::face_detect::FaceBox {
            x1: 0,
            y1: 0,
            x2: 2048,
            y2: 2048,
            confidence: 0.99,
        };
        let plan = face_pass::plan_crop(
            &face,
            2048,
            2048,
            detail.padding,
            detail.guide_size,
            detail.fits_free_window(),
        )
        .unwrap();
        let request = crop_request(&params, &plan, "blue eyes, portrait", "AAAA".into(), 0);
        assert_eq!(
            (request.width, request.height, request.batch_size),
            (1024, 1024, 1)
        );
        assert_eq!(request.steps, 40);
        let nai = request.novelai.unwrap();
        assert!(!nai.local_post_process && !nai.face_detail.enabled);
    }

    #[test]
    fn saved_experimental_tile_settings_are_ignored() {
        let detail: NovelAiFaceDetail = serde_json::from_value(serde_json::json!({
            "enabled": true, "guide_size": 768,
            "tile_large_faces": true, "tile_size": 1024, "tile_overlap": 128,
        }))
        .unwrap();
        assert!(detail.enabled);
        assert_eq!(detail.guide_size, 768);
        let saved = serde_json::to_value(detail).unwrap();
        for key in ["tile_large_faces", "tile_size", "tile_overlap"] {
            assert!(saved.get(key).is_none());
        }
    }

    #[test]
    fn steps_are_clamped_to_the_free_window_under_fit_free() {
        let out = crop_request(&params(), &plan(), "portrait", "AAAA".into(), 0);
        assert_eq!(out.steps, face_pass::FREE_STEPS);
    }

    #[test]
    fn allow_paid_keeps_the_panels_step_count() {
        let mut base = params();
        base.novelai.as_mut().unwrap().face_detail.anlas_policy = "allow_paid".into();
        let out = crop_request(&base, &plan(), "portrait", "AAAA".into(), 0);
        assert_eq!(out.steps, 40);
    }

    #[test]
    fn each_face_gets_its_own_seed_but_a_random_seed_stays_random() {
        let out = crop_request(&params(), &plan(), "portrait", "AAAA".into(), 2);
        assert_eq!(out.seed, 1004);

        let mut random = params();
        random.seed = -1;
        let out = crop_request(&random, &plan(), "portrait", "AAAA".into(), 2);
        assert_eq!(out.seed, -1);
    }

    #[test]
    fn face_seeds_wrap_inside_novelais_u32_range() {
        use crate::novelai::MAX_SEED;
        // A resolved seed at the top of the range used to step past it.
        let mut top = params();
        top.seed = MAX_SEED;
        let out = crop_request(&top, &plan(), "portrait", "AAAA".into(), 0);
        assert_eq!(out.seed, 1);
        let out = crop_request(&top, &plan(), "portrait", "AAAA".into(), 3);
        assert_eq!(out.seed, 4);

        for seed in [0, 1, MAX_SEED - 2, MAX_SEED - 1, MAX_SEED, i64::MAX] {
            for index in [0usize, 1, 7, 100] {
                let s = face_seed(seed, index);
                assert!((0..=MAX_SEED).contains(&s), "seed {seed} face {index}: {s}");
            }
        }
        // Distinct faces still get distinct seeds across the wrap.
        assert_ne!(face_seed(MAX_SEED - 2, 0), face_seed(MAX_SEED - 2, 1));
    }

    #[test]
    fn the_crop_request_takes_the_panels_strength_and_no_noise() {
        let out = crop_request(&params(), &plan(), "portrait", "AAAA".into(), 0);
        let nai = out.novelai.expect("nai block");
        assert!((nai.strength - 0.35).abs() < 1e-9);
        assert!(nai.noise.abs() < 1e-9);
    }

    #[test]
    fn the_crop_request_cannot_recurse_into_another_pass() {
        let out = crop_request(&params(), &plan(), "portrait", "AAAA".into(), 0);
        let nai = out.novelai.expect("nai block");
        assert!(!nai.face_detail.enabled);
        assert!(!nai.local_post_process);
    }

    #[test]
    fn the_crop_request_builds_a_payload_with_no_character_captions() {
        let out = crop_request(&params(), &plan(), "portrait, close-up", "AAAA".into(), 0);
        let body = build_request(&out).expect("valid request");
        let text = body.to_string();
        assert!(
            !text.contains("blue hair"),
            "character prompt leaked: {text}"
        );
        assert_eq!(body["parameters"]["use_coords"], false);
        assert_eq!(body["action"], "img2img");
    }

    #[test]
    fn the_crop_request_clears_vibes_and_director_references() {
        use crate::novelai::params::{NovelAiDirectorReference, NovelAiVibe};

        let mut base = params();
        let nai = base.novelai.as_mut().unwrap();
        nai.vibes = vec![NovelAiVibe {
            encoding: Some("encoded".into()),
            strength: 0.6,
            ..Default::default()
        }];
        nai.director_references = vec![NovelAiDirectorReference {
            image: "refpng".into(),
            description: "character".into(),
            strength: 1.0,
            fidelity: 1.0,
            enabled: true,
            ..Default::default()
        }];

        let out = crop_request(&base, &plan(), "portrait, close-up", "AAAA".into(), 0);
        let out_nai = out.novelai.as_ref().unwrap();
        assert!(out_nai.vibes.is_empty());
        assert!(out_nai.director_references.is_empty());

        let body = build_request(&out).expect("valid request");
        assert!(body["parameters"].get("reference_image_multiple").is_none());
        assert!(body["parameters"]
            .get("director_reference_images")
            .is_none());
    }

    #[test]
    fn matched_character_negative_prompt_merges_without_duplicates() {
        let mut base = params();
        base.negative_prompt = "lowres, blurry, ugly".into();
        let out = crop_request_with_negative(
            &base,
            &plan(),
            "portrait, close-up",
            "AAAA".into(),
            0,
            Some("blurry, extra_eyes, bad teeth"),
        );
        assert_eq!(
            out.negative_prompt,
            "lowres, blurry, ugly, extra_eyes, bad teeth"
        );
    }

    #[test]
    fn infill_repaint_mode_sets_mask_and_inpaint_strength_on_v5_full() {
        let mut base = params();
        base.checkpoint = "nai-diffusion-5-full".into();
        let detail = &mut base.novelai.as_mut().unwrap().face_detail;
        detail.repaint_mode = "infill".into();
        detail.strength = 0.45;

        let alpha = vec![1.0_f32; (plan().w * plan().h) as usize];
        let mask_b64 = encode_infill_mask_b64(&plan(), &alpha);
        assert!(mask_b64.is_some());

        let out = crop_request_full(&base, &plan(), "portrait", "AAAA".into(), mask_b64, 0, None);
        assert!(out.mask_image.is_some());
        let nai = out.novelai.as_ref().unwrap();
        assert_eq!(nai.action, "infill");
        assert!((nai.inpaint_strength - 0.45).abs() < 1e-9);
        assert!(nai.add_original_image);

        let body = build_request(&out).expect("valid infill crop request");
        assert_eq!(body["action"], "infill");
        assert!(body["parameters"].get("mask").is_some());
    }

    #[test]
    fn infill_repaint_mode_falls_back_to_img2img_on_v5_curated() {
        let mut base = params();
        base.checkpoint = "nai-diffusion-5-curated".into();
        base.novelai.as_mut().unwrap().face_detail.repaint_mode = "infill".into();

        let out = crop_request_full(
            &base,
            &plan(),
            "portrait",
            "AAAA".into(),
            Some("MASK".into()),
            0,
            None,
        );
        assert!(out.mask_image.is_none());
        assert_eq!(out.novelai.as_ref().unwrap().action, "img2img");
    }

    #[test]
    fn keep_character_reference_preserves_char_and_strips_outfit_and_vibes() {
        use crate::novelai::params::{NovelAiDirectorReference, NovelAiVibe};

        let mut base = params();
        let nai = base.novelai.as_mut().unwrap();
        nai.face_detail.keep_character_reference = true;
        nai.vibes = vec![NovelAiVibe {
            encoding: Some("encoded".into()),
            strength: 0.6,
            ..Default::default()
        }];
        nai.director_references = vec![
            NovelAiDirectorReference {
                image: "charpng".into(),
                description: "character_mainoutfit".into(),
                strength: 0.9,
                fidelity: 1.0,
                enabled: true,
                ..Default::default()
            },
            NovelAiDirectorReference {
                image: "outfitpng".into(),
                description: "costume".into(),
                strength: 1.0,
                fidelity: 1.0,
                enabled: true,
                ..Default::default()
            },
        ];

        let out = crop_request(&base, &plan(), "portrait", "AAAA".into(), 0);
        let out_nai = out.novelai.unwrap();
        assert!(out_nai.vibes.is_empty());
        assert_eq!(out_nai.director_references.len(), 1);
        assert_eq!(out_nai.director_references[0].image, "charpng");
        assert_eq!(out_nai.director_references[0].description, "character");
    }

    #[test]
    fn face_effort_and_disable_variety_plus_controls_apply_to_crop() {
        // V5 Full medium effort swaps to the distilled checkpoint and keeps
        // Variety+ disabled even when disable_variety_plus is false.
        let mut v5_base = params();
        v5_base.checkpoint = "nai-diffusion-5-full".into();
        let v5_nai = v5_base.novelai.as_mut().unwrap();
        v5_nai.variety_plus = true;
        v5_nai.face_detail.effort = "medium".into();
        v5_nai.face_detail.disable_variety_plus = false;

        let out_v5 = crop_request(&v5_base, &plan(), "portrait", "AAAA".into(), 0);
        let body_v5 = build_request(&out_v5).expect("valid medium crop");
        assert_eq!(body_v5["model"], "nai-diffusion-5-full-medium");
        assert_eq!(body_v5["parameters"]["steps"], 14);
        assert!(body_v5["parameters"]["skip_cfg_above_sigma"].is_null());

        // On V4.5 Full (which supports Variety+), disable_variety_plus controls
        // whether skip_cfg_above_sigma is cleared on the crop request.
        let mut base = params();
        base.checkpoint = "nai-diffusion-4-5-full".into();
        let nai = base.novelai.as_mut().unwrap();
        nai.variety_plus = true;
        nai.face_detail.disable_variety_plus = true;

        let out = crop_request(&base, &plan(), "portrait", "AAAA".into(), 0);
        let body = build_request(&out).expect("valid v4.5 crop");
        assert!(body["parameters"]["skip_cfg_above_sigma"].is_null());

        base.novelai
            .as_mut()
            .unwrap()
            .face_detail
            .disable_variety_plus = false;
        let out_vp = crop_request(&base, &plan(), "portrait", "AAAA".into(), 0);
        let body_vp = build_request(&out_vp).expect("valid variety crop");
        assert!(
            body_vp["parameters"]["skip_cfg_above_sigma"]
                .as_f64()
                .unwrap()
                > 0.0
        );
    }
}
