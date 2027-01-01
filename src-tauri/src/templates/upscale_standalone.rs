//! Free local post-process for images that were generated off-box.
//!
//! A NovelAI generation is already paid for by the time it lands, so running a
//! local pass over it costs nothing but GPU time. Rather than hand-assembling a
//! second graph, this module derives a `GenerationParams` describing a
//! refine-only pass and hands it to the ordinary [`super::build_workflow`],
//! which keeps the v-pred, cascade, rectified-flow and smart-guidance
//! injections in one place.
//!
//! `refine_only` means the NovelAI image is loaded and handed straight to the
//! upscale chain, with no base sampling pass of its own. A low-denoise img2img
//! round-trip was tried in between and made the result worse, so the pass is
//! back to being what it says on the tin: an upscale, then a face fix if that
//! is on. Everything it renders with therefore comes from the upscale and
//! face-fix panels, which is where the user can see and change it.
//!
//! The two settings those panels do not own are the sampler and its guidance.
//! In NovelAI mode the sampler panel is hidden, so `params.sampler_name` is
//! whatever ComfyUI value was left behind and `params.cfg` is NovelAI's own
//! guidance scale, tuned for a model that is not the one about to sample. The
//! frontend fills `local_sampler`, `local_scheduler` and `local_cfg` from the
//! picked model's recommendation to cover that gap.

use serde_json::Value;

use crate::comfyui::types::GenerationParams;

fn local_upscale_enabled(params: &GenerationParams) -> bool {
    params.upscale_enabled
        && params.upscale_method != crate::novelai::enhance::ENHANCE_UPSCALE_METHOD
}

/// True when the local post-process needs a local checkpoint/diffusion model to
/// sample with. SeedVR2 and pure pixel upscale (`denoise <= 0.001`) without the
/// local face detailer load no base checkpoint at all.
pub fn needs_local_checkpoint(params: &GenerationParams) -> bool {
    let Some(nai) = params.novelai.as_ref() else {
        return true;
    };
    !(local_upscale_enabled(params)
        && !nai.face_detail.uses_local_engine()
        && (matches!(params.upscale_method.as_str(), "seedvr2" | "kandinsky_sr")
            || super::upscale::is_pure_pixel_upscale(params)))
}

/// Is a local pass possible at all, whether or not one was asked for?
///
/// Usually requires `local_checkpoint` because ComfyUI cannot load NovelAI
/// model names. Checkpoint-free paths (SeedVR2 or pure pixel upscale without
/// local face detailing) can run even with `local_checkpoint == None`.
pub fn can_run(params: &GenerationParams) -> bool {
    params.novelai.as_ref().is_some_and(|nai| {
        !needs_local_checkpoint(params)
            || nai
                .local_checkpoint
                .as_deref()
                .is_some_and(|c| !c.trim().is_empty())
    })
}

/// Does this request ask for the automatic pass after a NovelAI generation?
///
/// Separate from [`can_run`] because `local_post_process` means "do this every
/// time". An explicit Refine click is a request in its own right and must not be
/// gated on that toggle, which is why [`build_params`] checks only [`can_run`].
pub fn is_requested(params: &GenerationParams) -> bool {
    let Some(nai) = params.novelai.as_ref() else {
        return false;
    };
    // `facefix_enabled` is deliberately not an input here. It belongs to the
    // FaceFix panel, which is hidden in NovelAI mode, so a user who left it on
    // in local mode would otherwise arm a face pass they can neither see nor
    // configure. The NovelAI face-detail panel is the only thing that asks for
    // faces here, and only when its engine is the local one.
    nai.local_post_process
        && can_run(params)
        && (local_upscale_enabled(params) || nai.face_detail.uses_local_engine())
}

/// Derive the refine-only parameters for the local pass.
///
/// `input_filename` is the name the NovelAI PNG was uploaded under in
/// ComfyUI's input directory, i.e. what `LoadImage` will resolve.
///
/// Returns `None` when [`can_run`] would be false, i.e. when no local model is
/// configured to sample with. Callers that only want the *automatic* pass check
/// [`is_requested`] first, as `novelai::run_local_post_process` does.
pub fn build_params(params: &GenerationParams, input_filename: &str) -> Option<GenerationParams> {
    if !can_run(params) {
        return None;
    }
    let nai = params.novelai.as_ref()?;

    let mut out = params.clone();
    if out.upscale_method == crate::novelai::enhance::ENHANCE_UPSCALE_METHOD {
        out.upscale_enabled = false;
    }

    out.mode = "img2img".to_string();
    // Refine-only: load the NovelAI image and hand it straight to the upscale
    // chain, with no base sampling pass. `out.denoise` and `out.steps` are
    // therefore never read; the upscale panel's own denoise and step count are.
    out.refine_only = true;
    out.input_image = Some(input_filename.to_string());
    // The NovelAI mask (if any) applied to NovelAI's own infill pass. The local
    // pass works on the finished image and must not be masked by it.
    out.mask_image = None;
    out.grow_mask_by = None;

    let needs_ckpt = needs_local_checkpoint(params);
    if needs_ckpt {
        // Local model identity. `model_architecture` and `is_vpred_model` describe
        // the *sampling* model, so they have to follow the checkpoint swap or the
        // injections would be applied on the strength of the NovelAI model's
        // metadata.
        out.checkpoint = nai.local_checkpoint.clone()?;
        out.model_architecture = nai.local_architecture.clone().unwrap_or_default();
        out.is_vpred_model = nai.local_is_vpred;
        // The same family test the frontend and the regional path use. NAG, APG
        // and the v-pred patch are SDXL UNet patchers, so an Anima refiner must
        // not count.
        out.is_sdxl_like = super::is_sdxl_like_family(&out.model_architecture);
        // Loader mode follows the file the user picked. A split-file model (Anima,
        // Flux, Chroma, ...) has no text encoder or VAE baked in, so it needs
        // UNETLoader + CLIPLoader + VAELoader; the frontend resolves the companion
        // files when the model is chosen.
        out.use_split_model = nai.local_use_split_model;
        if out.use_split_model {
            out.diffusion_model = Some(out.checkpoint.clone());
            out.clip_model = nai.local_clip_model.clone();
            // A registered family's loader type is the family's, so a type saved
            // before it was registered (Flux.1 used "chroma") cannot go stale.
            out.clip_type = crate::architectures::text_encoder(&out.model_architecture)
                .map(|encoder| encoder.clip_type.to_string())
                .or_else(|| nai.local_clip_type.clone());
            out.architecture_files = nai.local_architecture_files.clone();
        } else {
            out.diffusion_model = None;
            out.clip_model = None;
            out.clip_type = None;
            out.architecture_files.clear();
        }
        out.vae = nai.local_vae.clone().filter(|v| !v.trim().is_empty());
        // Misplaced file: a split-file model sitting in checkpoints/, or a full
        // checkpoint sitting in diffusion_models/. ComfyUI's stock loaders validate
        // the name against their own folder listing, so those load by absolute path
        // instead. `resolved_model_path` is filled in by the caller, which has the
        // config the lookup needs.
        let category = nai
            .local_model_category
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty());
        out.model_source_category = match category {
            Some("checkpoints") if out.use_split_model => Some("checkpoints".to_string()),
            Some("diffusion_models") if !out.use_split_model => {
                Some("diffusion_models".to_string())
            }
            _ => None,
        };
        out.resolved_model_path = None;
    } else {
        out.checkpoint = String::new();
        out.model_architecture = String::new();
        out.is_vpred_model = false;
        out.is_sdxl_like = false;
        out.use_split_model = false;
        out.diffusion_model = None;
        out.clip_model = None;
        out.clip_type = None;
        out.architecture_files.clear();
        out.vae = None;
        out.model_source_category = None;
        out.resolved_model_path = None;
    }

    // Sampler and guidance follow the local model, because nothing in the UI
    // sets them in NovelAI mode: the sampler panel is hidden, so these are
    // still the NovelAI request's values. Steps and denoise are deliberately
    // not overridden, since the upscale and face-fix panels own those and the
    // user can see them. `None` means no recommendation was known, so the
    // top-level value is left in place rather than guessed at.
    if let Some(sampler) = nai
        .local_sampler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.sampler_name = sampler.to_string();
    }
    if let Some(scheduler) = nai
        .local_scheduler
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.scheduler = scheduler.to_string();
    }
    if let Some(cfg) = nai.local_cfg.filter(|c| *c > 0.0) {
        out.cfg = cfg;
    }

    // NovelAI LoRAs do not exist locally, while `local_loras` are explicitly
    // chosen for the local refiner checkpoint.
    out.loras = if needs_ckpt {
        nai.local_loras
            .iter()
            .filter(|l| !l.name.trim().is_empty())
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    out.controlnet = None;
    out.controlnets.clear();
    out.style_transfer_enabled = false;
    // The Style Reference panel is hidden in NovelAI mode, so a reference left
    // on in local mode would otherwise steer the refine unseen.
    out.style_ref_enabled = false;
    out.detail_segments = Vec::new();
    out.positive_regions = Vec::new();
    out.positive_segments = Vec::new();
    out.negative_segments = Vec::new();
    out.smart_guidance = false;
    out.nag_enabled = false;
    out.apg_enabled = false;
    out.vpred_rescale_cfg = false;
    out.anima_teacache_enabled = false;
    out.easycache_enabled = false;
    out.torch_compile_enabled = false;
    out.seamless_tiling = "off".to_string();
    out.sparse_attention = String::new();
    out.sparse_attention_ref_only = false;
    out.moody_moss_hd = false;
    out.moody_moss = None;
    out.transparent_background = false;
    out.self_correction = false;
    out.guide_image_enabled = false;
    out.guide_image = None;
    out.pause_at_step = None;
    out.resume_stages.clear();
    out.resume_edit_image = None;
    out.resume_edit_mask = None;

    // A NovelAI request carries its prompt as the user wrote it, NovelAI weight
    // syntax included, and `CLIPTextEncode` would take `1.2::tag::` and `{tag}`
    // literally. Translated here into ComfyUI syntax, then adjusted for the
    // selected `local_prompt_mode` (`"scene"`, `"quality_only"`, `"custom"`).
    let translated_pos = crate::novelai::prompt_syntax::from_novelai(&out.positive_prompt);
    let translated_neg = crate::novelai::prompt_syntax::from_novelai(&out.negative_prompt);
    match nai.local_prompt_mode.trim().to_ascii_lowercase().as_str() {
        "quality_only" => {
            out.positive_prompt = out.upscale_positive_prompt.clone().unwrap_or_default();
            out.negative_prompt = out.upscale_negative_prompt.clone().unwrap_or_default();
        }
        "custom" => {
            out.positive_prompt = nai.local_positive_prompt.clone().unwrap_or_default();
            out.negative_prompt = nai.local_negative_prompt.clone().unwrap_or_default();
        }
        _ => {
            out.positive_prompt = translated_pos;
            out.negative_prompt = translated_neg;
            if let Some(pos) = nai.local_positive_prompt.clone() {
                out.positive_prompt = pos;
            }
            if let Some(neg) = nai.local_negative_prompt.clone() {
                out.negative_prompt = neg;
            }
        }
    }

    // Faces come from the NovelAI face-detail panel, never from FaceFix. In
    // NovelAI mode FaceFix is hidden, so `facefix_*` is whatever the user last
    // set in local mode: left alone, the new panel's sliders would build a
    // graph out of settings the user cannot see. Mapped rather than read
    // directly because the detailer template is shared with local mode.
    let face = &nai.face_detail;
    out.facefix_enabled = face.uses_local_engine();
    if out.facefix_enabled {
        out.facefix_detector = Some(face.detector_model.clone());
        out.facefix_bbox_threshold = face.threshold;
        out.facefix_bbox_padding = face.padding;
        out.facefix_guide_size = face.guide_size;
        out.facefix_feather = face.feather;
        out.facefix_max_faces = face.max_faces;
        out.facefix_use_seg_mask = Some(face.use_seg_mask);
        out.facefix_color_match = Some(face.color_match);
        out.facefix_max_face_ratio = face.max_face_ratio;
        out.facefix_steps = face.steps.max(1);
        // NovelAI `strength` and ComfyUI `denoise` are the same dial under two
        // names, and the panel shows one slider for both engines.
        out.facefix_denoise = face.strength;
        // The tagger runs on a Rust-side crop when `populate_local_facefix_per_face`
        // runs; when upscaling shifts geometry or detection falls back to the node,
        // `facefix_prompt_override` ensures the full scene prompt never reaches a face crop.
        let (prompt, _tier) = crate::novelai::face_pass::build_face_prompt_for_detector(
            face,
            &out.positive_prompt,
            None,
            &[],
            &face.detector_model,
        );
        out.facefix_prompt_override = Some(prompt);
        out.facefix_auto_prompt = false;
    }

    // One image in, one image out. The NovelAI batch has already been split
    // into individual deliveries by the time this runs.
    out.batch_size = 1;
    // The caller delivers the NovelAI image itself, before this pass is even
    // submitted, so that paid work is not lost if the local pass fails. Saving
    // the pre-upscale image here would only add a third, near-duplicate frame
    // to the gallery.
    out.save_pre_upscale_image = false;

    // Nothing downstream should re-enter the NovelAI path from these params.
    out.novelai = None;

    Some(out)
}

/// Point a ComfyUI request at the local model when the picked checkpoint is a
/// NovelAI one.
///
/// The Refine button, and anything else that submits the store's params
/// straight to ComfyUI, carries whatever the model picker holds. In NovelAI
/// mode that is a NovelAI model id, and `CheckpointLoaderSimple` rejects it with
/// `value_not_in_list` because no such file exists on disk. The swap is exactly
/// the one the automatic post-process already performs, so it is reused rather
/// than written twice.
///
/// A no-op for every ordinary ComfyUI request, so both generate entry points
/// (the Tauri command and the browser-mode route) call it unconditionally.
pub fn rewrite_novelai_request(params: &mut GenerationParams) -> Result<(), String> {
    // Video loads its own models from `video_*` and never touches `checkpoint`.
    // Leaving a NovelAI model selected in image mode must neither reject video
    // nor rewrite it into a local img2img refine pass if a stale `input_image`
    // is still populated.
    if params.mode == "video" || !crate::novelai::is_novelai_model(&params.checkpoint) {
        return Ok(());
    }

    // Without an input image there is nothing local to work on: this would be a
    // from-scratch generation on a model ComfyUI does not have. That is a
    // routing mistake upstream, so name it rather than silently rewriting it
    // into a refine of nothing.
    let input = params
        .input_image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            format!(
                "'{}' is a NovelAI model, which ComfyUI cannot load. Only a local pass over an image that already exists can run here.",
                params.checkpoint
            )
        })?
        .to_string();

    let derived = build_params(params, &input).ok_or_else(|| {
        "Refining a NovelAI image runs on a local model, and none is set. Pick one under Local post-process in the NovelAI panel.".to_string()
    })?;
    *params = derived;
    Ok(())
}

/// Build the ComfyUI workflow for the local pass, or `None` if it is not
/// applicable.
pub fn build(params: &GenerationParams, input_filename: &str, seed: i64) -> Option<Value> {
    let derived = build_params(params, input_filename)?;
    Some(super::build_workflow(&derived, seed, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::novelai::params::NovelAiParams;

    fn base() -> GenerationParams {
        let json = serde_json::json!({
            "mode": "txt2img",
            "positive_prompt": "1.3::masterpiece::, girl",
            "negative_prompt": "1.1::bad::",
            "checkpoint": "nai-diffusion-4-5-full",
            "vae": null,
            "loras": [],
            "sampler_name": "k_euler_ancestral",
            "scheduler": "karras",
            "steps": 23,
            "cfg": 7.0,
            "seed": "12345",
            "width": 1024,
            "height": 1024,
            "batch_size": 4,
            "denoise": 1.0,
            "input_image": null,
            "mask_image": null,
            "grow_mask_by": null,
            "upscale_enabled": true,
            "upscale_method": "model",
            "upscale_model": "4x-UltraSharp.pth",
            "upscale_scale": 2.0,
            "upscale_denoise": 0.18,
            "upscale_steps": 20,
            "upscale_tile_size": 1024,
            "upscale_tiling": true,
        });
        serde_json::from_value(json).expect("base params")
    }

    fn with_nai(nai: NovelAiParams) -> GenerationParams {
        let mut p = base();
        p.novelai = Some(nai);
        p
    }

    fn local_nai() -> NovelAiParams {
        NovelAiParams {
            model: "nai-diffusion-4-5-full".into(),
            local_post_process: true,
            local_checkpoint: Some("animaPencilXL.safetensors".into()),
            local_architecture: Some("anima".into()),
            local_sampler: Some("er_sde".into()),
            local_scheduler: Some("sgm_uniform".into()),
            local_cfg: Some(4.0),
            local_positive_prompt: Some("(masterpiece:1.3), girl".into()),
            local_negative_prompt: Some("(bad:1.1)".into()),
            ..Default::default()
        }
    }

    #[test]
    fn no_novelai_block_means_no_local_pass() {
        assert!(!is_requested(&base()));
        assert!(build_params(&base(), "nai.png").is_none());
    }

    #[test]
    fn a_local_pass_without_a_checkpoint_is_skipped() {
        // Otherwise the graph would ask ComfyUI to load "nai-diffusion-4-5-full"
        // and the user would lose the post-process to a confusing load error.
        let nai = NovelAiParams {
            local_checkpoint: None,
            ..local_nai()
        };
        assert!(!is_requested(&with_nai(nai)));
    }

    #[test]
    fn a_local_pass_with_nothing_to_do_is_skipped() {
        let mut p = with_nai(local_nai());
        p.upscale_enabled = false;
        p.facefix_enabled = false;
        assert!(!is_requested(&p));
    }

    #[test]
    fn a_face_pass_alone_is_enough_to_run() {
        // Faces come from the NovelAI face-detail panel now, not from
        // `facefix_enabled`; see the stale-toggle test below.
        let mut nai = local_nai();
        nai.face_detail.enabled = true;
        nai.face_detail.detailer_engine = "local".into();
        let mut p = with_nai(nai);
        p.upscale_enabled = false;
        assert!(is_requested(&p));
    }

    #[test]
    fn derived_params_describe_a_refine_only_img2img() {
        let p = with_nai(local_nai());
        let out = build_params(&p, "nai-abc.png").expect("derived");
        assert_eq!(out.mode, "img2img");
        // No base sampling pass of its own: the loaded image goes straight to
        // the upscale chain, which brings its own denoise and step count.
        assert!(out.refine_only);
        assert_eq!(out.input_image.as_deref(), Some("nai-abc.png"));
        assert_eq!(out.batch_size, 1);
    }

    #[test]
    fn derived_params_sample_with_the_local_models_recommendation() {
        // The base params carry NovelAI's own sampler and guidance, and neither
        // is a thing a ComfyUI KSampler can be handed. Step count is absent on
        // purpose: the upscale panel owns that one.
        let p = with_nai(local_nai());
        assert_eq!(p.sampler_name, "k_euler_ancestral");
        let out = build_params(&p, "nai-abc.png").expect("derived");
        assert_eq!(out.sampler_name, "er_sde");
        assert_eq!(out.scheduler, "sgm_uniform");
        assert!((out.cfg - 4.0).abs() < 1e-9);
        assert_eq!(out.steps, p.steps);
    }

    #[test]
    fn an_unknown_local_model_keeps_the_top_level_sampling() {
        // No recommendation to give: guessing would be worse than leaving the
        // settings the user can see in the sampler panel alone.
        let nai = NovelAiParams {
            local_sampler: None,
            local_scheduler: None,
            local_cfg: None,
            ..local_nai()
        };
        let p = with_nai(nai);
        let out = build_params(&p, "nai-abc.png").expect("derived");
        assert_eq!(out.sampler_name, p.sampler_name);
        assert_eq!(out.scheduler, p.scheduler);
        assert!((out.cfg - p.cfg).abs() < 1e-9);
    }

    #[test]
    fn derived_params_swap_in_the_local_model_identity() {
        let p = with_nai(local_nai());
        let out = build_params(&p, "nai-abc.png").expect("derived");
        assert_eq!(out.checkpoint, "animaPencilXL.safetensors");
        assert_eq!(out.model_architecture, "anima");
        assert!(!out.is_sdxl_like, "Anima is not an SDXL UNet");
        assert!(!out.use_split_model);
        assert!(out.novelai.is_none());
    }

    fn split_nai() -> NovelAiParams {
        NovelAiParams {
            local_checkpoint: Some("anima_pencil.safetensors".into()),
            local_model_category: Some("diffusion_models".into()),
            local_use_split_model: true,
            local_clip_model: Some("clip_l.safetensors".into()),
            local_clip_type: Some("sdxl".into()),
            local_vae: Some("sdxl_vae.safetensors".into()),
            ..local_nai()
        }
    }

    #[test]
    fn a_split_file_model_keeps_its_own_loaders() {
        let out = build_params(&with_nai(split_nai()), "nai-abc.png").expect("derived");
        assert!(out.use_split_model);
        assert_eq!(
            out.diffusion_model.as_deref(),
            Some("anima_pencil.safetensors")
        );
        assert_eq!(out.clip_model.as_deref(), Some("clip_l.safetensors"));
        assert_eq!(out.clip_type.as_deref(), Some("sdxl"));
        assert_eq!(out.vae.as_deref(), Some("sdxl_vae.safetensors"));
        // Filed where its loader expects it, so no absolute-path fallback.
        assert!(out.model_source_category.is_none());
    }

    /// Flux.1 needs CLIP-L beside T5: the local pass carries the slot files
    /// over, fixes a stale saved loader type and loads both encoders.
    #[test]
    fn a_split_flux_local_pass_loads_both_encoders() {
        let mut nai = split_nai_flux();
        nai.local_clip_type = Some("chroma".into());
        let out = build_params(&with_nai(nai.clone()), "nai-abc.png").expect("derived");
        assert_eq!(out.clip_type.as_deref(), Some("flux"));
        assert_eq!(
            out.architecture_files.get("clip_l").map(String::as_str),
            Some("clip_l.safetensors")
        );
        let wf = build(&with_nai(nai), "nai-abc.png", 1).expect("workflow");
        let dual: Vec<_> = wf
            .as_object()
            .expect("object")
            .values()
            .filter(|n| n["class_type"] == "DualCLIPLoader")
            .collect();
        assert_eq!(dual.len(), 1);
        assert_eq!(dual[0]["inputs"]["type"], "flux");
    }

    fn split_nai_flux() -> NovelAiParams {
        NovelAiParams {
            local_checkpoint: Some("flux1-dev-fp8.safetensors".into()),
            local_architecture: Some("flux1d".into()),
            local_clip_model: Some("t5xxl_fp16.safetensors".into()),
            local_clip_type: Some("flux".into()),
            local_vae: Some("ae.safetensors".into()),
            local_architecture_files: [("clip_l".to_string(), "clip_l.safetensors".to_string())]
                .into(),
            ..split_nai()
        }
    }

    #[test]
    fn the_split_graph_loads_the_unet_and_the_text_encoder() {
        let wf = build(&with_nai(split_nai()), "nai-abc.png", 12345).expect("workflow");
        let nodes = wf.as_object().expect("object");
        for class in ["UNETLoader", "CLIPLoader", "VAELoader"] {
            assert!(
                nodes.values().any(|n| n["class_type"] == class),
                "{class} missing from the split local pass"
            );
        }
        assert!(!nodes
            .values()
            .any(|n| n["class_type"] == "CheckpointLoaderSimple"));
    }

    #[test]
    fn a_misplaced_local_model_is_flagged_for_path_loading() {
        // A split file dropped into models/checkpoints/: the stock UNETLoader
        // validates names against its own folder listing and would reject it.
        let nai = NovelAiParams {
            local_model_category: Some("checkpoints".into()),
            ..split_nai()
        };
        let out = build_params(&with_nai(nai), "nai-abc.png").expect("derived");
        assert_eq!(out.model_source_category.as_deref(), Some("checkpoints"));
        // The caller fills this in; nothing stale may survive the clone.
        assert!(out.resolved_model_path.is_none());

        // ...and the mirror case, a full checkpoint filed under diffusion_models/.
        let nai = NovelAiParams {
            local_model_category: Some("diffusion_models".into()),
            local_use_split_model: false,
            ..split_nai()
        };
        let out = build_params(&with_nai(nai), "nai-abc.png").expect("derived");
        assert_eq!(
            out.model_source_category.as_deref(),
            Some("diffusion_models")
        );
    }

    #[test]
    fn a_plain_checkpoint_drops_the_split_companions() {
        // Switching back from a split file must not leave its text encoder
        // pointed at a checkpoint that bakes its own in.
        let nai = NovelAiParams {
            local_use_split_model: false,
            local_model_category: Some("checkpoints".into()),
            ..split_nai()
        };
        let out = build_params(&with_nai(nai), "nai-abc.png").expect("derived");
        assert!(out.diffusion_model.is_none());
        assert!(out.clip_model.is_none());
        assert!(out.clip_type.is_none());
        assert!(out.model_source_category.is_none());
    }

    #[test]
    fn derived_params_prefer_the_local_prompt_overrides() {
        // When supplied, the overrides win over the top-level prompt.
        let p = with_nai(local_nai());
        let out = build_params(&p, "nai-abc.png").expect("derived");
        assert_eq!(out.positive_prompt, "(masterpiece:1.3), girl");
        assert_eq!(out.negative_prompt, "(bad:1.1)");
    }

    #[test]
    fn derived_params_fall_back_to_the_top_level_prompt() {
        let nai = NovelAiParams {
            local_positive_prompt: None,
            local_negative_prompt: None,
            ..local_nai()
        };
        let p = with_nai(nai);
        let out = build_params(&p, "nai-abc.png").expect("derived");
        // Translated out of the NovelAI syntax the request carries it in.
        assert_eq!(out.positive_prompt, "(masterpiece:1.30), girl");
        assert_eq!(out.negative_prompt, "(bad:1.10)");
    }

    #[test]
    fn derived_params_drop_the_novelai_side_of_the_request() {
        let mut p = with_nai(local_nai());
        p.mask_image = Some("mask.png".into());
        p.loras = serde_json::from_value(serde_json::json!([
            { "name": "style.safetensors", "strength_model": 1.0, "strength_clip": 1.0 }
        ]))
        .expect("loras");
        let out = build_params(&p, "nai-abc.png").expect("derived");
        assert!(out.mask_image.is_none());
        assert!(out.loras.is_empty());
        assert!(out.controlnet.is_none());
        assert!(!out.style_transfer_enabled);
        assert!(out.detail_segments.is_empty());
    }

    #[test]
    fn a_hidden_style_reference_does_not_reach_the_refine() {
        let mut nai = local_nai();
        nai.local_checkpoint = Some("illustrious.safetensors".into());
        nai.local_architecture = Some("illustrious".into());
        let mut p = with_nai(nai);
        p.style_ref_enabled = true;
        p.style_ref_image = Some("style.png".into());
        let out = build_params(&p, "nai-abc.png").expect("derived");
        assert!(!out.style_ref_enabled);
        assert!(out.is_sdxl_like, "Illustrious is SDXL-like");

        let wf = build(&p, "nai-abc.png", 12345).expect("workflow");
        let classes: Vec<&str> = wf
            .as_object()
            .unwrap()
            .values()
            .filter_map(|n| n["class_type"].as_str())
            .collect();
        assert!(
            !classes.iter().any(|c| c.contains("IPAdapter")),
            "style reference nodes in the refine: {classes:?}"
        );
    }

    #[test]
    fn an_anima_refiner_gets_no_sdxl_guidance_patches() {
        let mut nai = local_nai();
        nai.local_is_vpred = true;
        let mut p = with_nai(nai);
        p.nag_enabled = true;
        p.apg_enabled = true;
        let wf = build(&p, "nai-abc.png", 12345).expect("workflow");
        for class in ["NAGuidance", "APG", "ModelSamplingDiscrete"] {
            assert!(
                !wf.as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["class_type"] == class),
                "{class} patched an Anima refiner"
            );
        }
    }

    #[test]
    fn the_graph_loads_the_uploaded_image_and_never_samples_it_twice() {
        let p = with_nai(local_nai());
        let wf = build(&p, "nai-abc.png", 12345).expect("workflow");
        let nodes = wf.as_object().expect("object");

        let load = nodes
            .values()
            .find(|n| n["class_type"] == "LoadImage")
            .expect("LoadImage present");
        assert_eq!(load["inputs"]["image"], "nai-abc.png");

        // Refine-only means exactly one sampling pass (the upscale refiner). A
        // second KSampler would mean the base img2img round-trip crept back in
        // and the paid image got re-denoised at full strength. Counting
        // VAEEncode nodes cannot say this: the upscale chain encodes the
        // upscaled pixels itself, plain or tiled depending on settings that
        // have nothing to do with how many times the image is sampled.
        let samplers = nodes
            .values()
            .filter(|n| n["class_type"] == "KSampler")
            .count();
        assert_eq!(samplers, 1, "refine-only must sample exactly once");

        assert!(nodes
            .values()
            .any(|n| n["class_type"] == "MooshieSaveImage"));
    }

    #[test]
    fn the_refine_keeps_the_models_full_cfg() {
        // The upscale chain normally halves CFG because the base sampling pass
        // already applied the model's full guidance. Refine-only has no base
        // pass, so this KSampler is the only guidance the image ever gets, and
        // halving it under-guides the refine and leaves the upscaler's noise in.
        let p = with_nai(local_nai());
        let wf = build(&p, "nai-abc.png", 12345).expect("workflow");
        let nodes = wf.as_object().expect("object");

        let samplers: Vec<_> = nodes
            .values()
            .filter(|n| n["class_type"] == "KSampler")
            .collect();
        assert_eq!(samplers.len(), 1, "refine-only samples exactly once");
        let cfg = samplers[0]["inputs"]["cfg"].as_f64().expect("cfg");
        assert!(
            (cfg - 4.0).abs() < 1e-9,
            "expected Anima's own CFG, got {cfg}"
        );
    }

    #[test]
    fn a_request_with_no_local_pass_builds_no_graph() {
        assert!(build(&base(), "nai-abc.png", 1).is_none());
    }

    #[test]
    fn an_ordinary_comfyui_request_is_left_alone() {
        let mut p = base();
        p.checkpoint = "Juice.safetensors".into();
        p.novelai = None;
        let before = p.clone();
        rewrite_novelai_request(&mut p).expect("no-op");
        assert_eq!(p.checkpoint, before.checkpoint);
        assert_eq!(p.mode, before.mode);
        assert!(!p.refine_only);
    }

    #[test]
    fn an_explicit_refine_swaps_the_model_without_the_auto_toggle() {
        // `local_post_process` is the "after every generation" toggle. A Refine
        // click is its own request and must work with it off, which is the bug
        // this covers: the NovelAI model id used to reach CheckpointLoaderSimple.
        let nai = NovelAiParams {
            local_post_process: false,
            ..local_nai()
        };
        let mut p = with_nai(nai);
        p.checkpoint = "nai-diffusion-5-full".into();
        p.mode = "img2img".into();
        p.input_image = Some("refine-abc.png".into());

        rewrite_novelai_request(&mut p).expect("rewritten");
        assert_eq!(p.checkpoint, "animaPencilXL.safetensors");
        assert_eq!(p.input_image.as_deref(), Some("refine-abc.png"));
        assert!(p.refine_only);
        assert!(p.novelai.is_none());
    }

    #[test]
    fn a_refine_with_no_local_model_says_so() {
        let nai = NovelAiParams {
            local_checkpoint: None,
            ..local_nai()
        };
        let mut p = with_nai(nai);
        p.checkpoint = "nai-diffusion-5-full".into();
        p.input_image = Some("refine-abc.png".into());

        let err = rewrite_novelai_request(&mut p).expect_err("no local model");
        assert!(err.contains("local model"), "unhelpful message: {err}");
    }

    #[test]
    fn a_novelai_model_with_nothing_to_refine_is_rejected() {
        // txt2img on a NovelAI model belongs on the NovelAI path; arriving here
        // is a routing mistake, and silently refining nothing would hide it.
        let mut p = with_nai(local_nai());
        p.checkpoint = "nai-diffusion-5-full".into();
        p.input_image = None;

        let err = rewrite_novelai_request(&mut p).expect_err("nothing to refine");
        assert!(err.contains("nai-diffusion-5-full"), "unhelpful: {err}");
    }

    #[test]
    fn video_mode_ignores_stale_novelai_checkpoint_without_input_image() {
        let mut p = base();
        p.mode = "video".into();
        p.checkpoint = "nai-diffusion-5-full".into();
        p.input_image = None;
        p.novelai = None;

        rewrite_novelai_request(&mut p).expect("video should ignore NovelAI checkpoint");
        assert_eq!(p.mode, "video");
        assert_eq!(p.checkpoint, "nai-diffusion-5-full");
        assert!(!p.refine_only);
    }

    #[test]
    fn video_mode_ignores_stale_novelai_checkpoint_with_stale_input_image() {
        let mut p = with_nai(local_nai());
        p.mode = "video".into();
        p.checkpoint = "nai-diffusion-5-full".into();
        p.input_image = Some("stale.png".into());

        rewrite_novelai_request(&mut p).expect("video should ignore stale NovelAI refine state");
        assert_eq!(p.mode, "video");
        assert_eq!(p.checkpoint, "nai-diffusion-5-full");
        assert!(!p.refine_only);
    }

    /// A NovelAI request with nothing but the face panel asking for work.
    fn face_only_nai(engine: &str) -> NovelAiParams {
        let mut nai = local_nai();
        nai.face_detail.enabled = true;
        nai.face_detail.detailer_engine = engine.into();
        nai
    }

    fn without_upscale(mut params: GenerationParams) -> GenerationParams {
        params.upscale_enabled = false;
        params
    }

    #[test]
    fn a_stale_facefix_toggle_no_longer_arms_the_local_chain() {
        // The FaceFix panel is hidden in NovelAI mode, so this flag is whatever
        // the user last left set in local mode.
        let mut p = without_upscale(with_nai(local_nai()));
        p.facefix_enabled = true;
        assert!(!is_requested(&p));
    }

    #[test]
    fn the_local_engine_arms_the_local_chain_on_its_own() {
        assert!(is_requested(&without_upscale(with_nai(face_only_nai(
            "local"
        )))));
    }

    #[test]
    fn the_novelai_engine_does_not_arm_the_local_chain() {
        // It is run in Rust, before this pass is even considered.
        assert!(!is_requested(&without_upscale(with_nai(face_only_nai(
            "novelai"
        )))));
        // ... but an upscale still asks for the local chain, faces or not.
        assert!(is_requested(&with_nai(face_only_nai("novelai"))));
    }

    #[test]
    fn the_local_branch_reads_the_face_panel_and_not_facefix() {
        let mut nai = face_only_nai("local");
        nai.face_detail.detector_model = "custom-face.pt".into();
        nai.face_detail.threshold = 0.42;
        nai.face_detail.padding = 1.8;
        nai.face_detail.guide_size = 768;
        nai.face_detail.feather = 33;
        nai.face_detail.max_faces = 2;
        nai.face_detail.steps = 26;
        nai.face_detail.strength = 0.31;

        let mut p = with_nai(nai);
        // Every FaceFix value set to something the assertions would catch.
        p.facefix_detector = Some("stale-detector.pt".into());
        p.facefix_guide_size = 512;
        p.facefix_max_faces = 8;
        p.facefix_steps = 20;
        p.facefix_denoise = 0.4;

        let out = build_params(&p, "nai.png").expect("derived");
        assert!(out.facefix_enabled);
        assert_eq!(out.facefix_detector.as_deref(), Some("custom-face.pt"));
        assert!((out.facefix_bbox_threshold - 0.42).abs() < 1e-9);
        assert!((out.facefix_bbox_padding - 1.8).abs() < 1e-9);
        assert_eq!(out.facefix_guide_size, 768);
        assert_eq!(out.facefix_feather, 33);
        assert_eq!(out.facefix_max_faces, 2);
        assert_eq!(out.facefix_steps, 26);
        assert!((out.facefix_denoise - 0.31).abs() < 1e-9);
    }

    #[test]
    fn the_local_branch_never_conditions_the_face_on_the_scene_prompt() {
        let mut p = with_nai(face_only_nai("local"));
        p.novelai.as_mut().unwrap().local_positive_prompt =
            Some("1girl, full body, standing in a forest, cowboy shot".into());

        let out = build_params(&p, "nai.png").expect("derived");
        let face = out.facefix_prompt_override.expect("override set");
        assert!(!face.contains("full body"), "scene prompt leaked: {face}");
        assert!(!face.contains("forest"), "scene prompt leaked: {face}");
        assert!(face.contains("portrait"), "no framing anchor: {face}");
        // The override exists precisely to bypass the extraction path and its
        // fall back to the full positive conditioning.
        assert!(!out.facefix_auto_prompt);
    }

    #[test]
    fn novelai_weight_syntax_is_translated_for_the_local_pass() {
        // The frontend sends a NovelAI prompt as typed. ComfyUI cannot read
        // that syntax, so the pass that hands it to ComfyUI converts it.
        let mut nai = local_nai();
        nai.local_positive_prompt = None;
        nai.local_negative_prompt = None;
        let mut p = with_nai(nai);
        p.positive_prompt = "1girl, 1.2::rain, night::, {smile}, -1::hat::".into();
        p.negative_prompt = "[blurry], (lowres:1.3)".into();

        let out = build_params(&p, "nai.png").expect("derived");
        assert_eq!(
            out.positive_prompt,
            "1girl, (rain, night:1.20), (smile:1.05), (hat:-1.00)"
        );
        assert_eq!(out.negative_prompt, "(blurry:0.95), (lowres:1.3)");
    }

    #[test]
    fn the_novelai_engine_leaves_the_local_chain_faceless() {
        // An upscale-only hand-off must not grow a face pass from the panel
        // that is being run in Rust instead.
        let out = build_params(&with_nai(face_only_nai("novelai")), "nai.png").expect("derived");
        assert!(!out.facefix_enabled);
    }

    #[test]
    fn hidden_local_flags_are_cleared_for_novelai_refiners() {
        let mut p = with_nai(local_nai());
        p.smart_guidance = true;
        p.nag_enabled = true;
        p.apg_enabled = true;
        p.vpred_rescale_cfg = true;
        p.anima_teacache_enabled = true;
        p.moody_moss_hd = true;
        p.moody_moss = Some(Default::default());
        p.transparent_background = true;
        p.self_correction = true;
        p.guide_image_enabled = true;
        p.guide_image = Some("guide.png".into());
        p.pause_at_step = Some(10);

        let out = build_params(&p, "nai.png").expect("derived");
        assert!(!out.smart_guidance);
        assert!(!out.nag_enabled);
        assert!(!out.apg_enabled);
        assert!(!out.vpred_rescale_cfg);
        assert!(!out.anima_teacache_enabled);
        assert!(!out.moody_moss_hd);
        assert!(out.moody_moss.is_none());
        assert!(!out.transparent_background);
        assert!(!out.self_correction);
        assert!(!out.guide_image_enabled);
        assert!(out.guide_image.is_none());
        assert!(out.pause_at_step.is_none());
        assert!(out.resume_stages.is_empty());
    }

    #[test]
    fn seedvr2_and_zero_denoise_run_without_local_checkpoint() {
        let mut seedvr2_p = with_nai(local_nai());
        seedvr2_p.novelai.as_mut().unwrap().local_checkpoint = None;
        seedvr2_p.upscale_method = "seedvr2".into();
        assert!(can_run(&seedvr2_p));
        let seedvr2_out = build_params(&seedvr2_p, "nai.png").expect("seedvr2 derived");
        assert!(crate::templates::is_checkpoint_free_refine(&seedvr2_out));
        crate::templates::validate_generation_params(&seedvr2_out).expect("seedvr2 validates");
        let wf = crate::templates::build_workflow(&seedvr2_out, 42, false);
        assert!(
            !wf.as_object()
                .unwrap()
                .values()
                .any(|n| n["class_type"] == "CheckpointLoaderSimple"),
            "seedvr2 should not load a checkpoint"
        );

        let mut pure_p = with_nai(local_nai());
        pure_p.novelai.as_mut().unwrap().local_checkpoint = None;
        pure_p.upscale_method = "model".into();
        pure_p.upscale_model = Some("4x-UltraSharp.pth".into());
        pure_p.upscale_denoise = 0.0;
        assert!(can_run(&pure_p));
        let pure_out = build_params(&pure_p, "nai.png").expect("pure pixel derived");
        assert!(crate::templates::is_checkpoint_free_refine(&pure_out));
        crate::templates::validate_generation_params(&pure_out).expect("pure pixel validates");
        let pure_wf = crate::templates::build_workflow(&pure_out, 42, false);
        let pure_nodes: Vec<_> = pure_wf.as_object().unwrap().values().collect();
        assert!(pure_nodes
            .iter()
            .any(|n| n["class_type"] == "ImageUpscaleWithModel"));
        assert!(!pure_nodes.iter().any(|n| n["class_type"] == "KSampler"));
    }

    #[test]
    fn local_prompt_mode_and_local_loras_are_honored() {
        let mut p = with_nai(local_nai());
        p.upscale_positive_prompt = Some("masterpiece, highres".into());
        p.upscale_negative_prompt = Some("worst quality".into());
        p.novelai.as_mut().unwrap().local_prompt_mode = "quality_only".into();
        p.novelai.as_mut().unwrap().local_loras = vec![crate::comfyui::types::LoraParam {
            name: "detail_tweaker.safetensors".into(),
            strength_model: 0.65,
            strength_clip: 0.65,
        }];
        let q_out = build_params(&p, "nai.png").expect("quality_only derived");
        assert_eq!(q_out.positive_prompt, "masterpiece, highres");
        assert_eq!(q_out.negative_prompt, "worst quality");
        assert_eq!(q_out.loras.len(), 1);
        assert_eq!(q_out.loras[0].name, "detail_tweaker.safetensors");

        p.novelai.as_mut().unwrap().local_prompt_mode = "custom".into();
        p.novelai.as_mut().unwrap().local_positive_prompt = Some("sharp focus".into());
        p.novelai.as_mut().unwrap().local_negative_prompt = Some("blur".into());
        let c_out = build_params(&p, "nai.png").expect("custom derived");
        assert_eq!(c_out.positive_prompt, "sharp focus");
        assert_eq!(c_out.negative_prompt, "blur");
    }

    #[test]
    fn novelai_enhance_alone_does_not_trigger_local_post_process() {
        let mut p = with_nai(local_nai());
        p.upscale_enabled = true;
        p.upscale_method = crate::novelai::enhance::ENHANCE_UPSCALE_METHOD.into();
        p.novelai.as_mut().unwrap().face_detail.enabled = false;
        assert!(!is_requested(&p));
    }

    #[test]
    fn novelai_enhance_with_local_face_detailer_runs_only_facefix() {
        let mut nai = local_nai();
        nai.face_detail.enabled = true;
        nai.face_detail.detailer_engine = "local".into();
        let mut p = with_nai(nai);
        p.upscale_enabled = true;
        p.upscale_method = crate::novelai::enhance::ENHANCE_UPSCALE_METHOD.into();

        assert!(is_requested(&p));
        let out = build_params(&p, "enhanced.png").expect("derived facefix only");
        assert!(!out.upscale_enabled);
        assert!(out.facefix_enabled);
    }

    #[test]
    fn kandinsky_sr_standalone_refine_is_checkpoint_free() {
        let mut p = base();
        p.upscale_enabled = true;
        p.upscale_method = "kandinsky_sr".into();
        p.upscale_scale = 2.0;
        p.upscale_creativity = 4.0;
        p.upscale_tile_size = 1024;
        let mut nai = local_nai();
        nai.local_checkpoint = None;
        nai.face_detail.enabled = false;
        p.novelai = Some(nai);

        assert!(!needs_local_checkpoint(&p));
        let out = build_params(&p, "nai.png").expect("kandinsky_sr builds without checkpoint");
        assert!(crate::templates::is_checkpoint_free_refine(&out));
        let wf = crate::templates::build_workflow(&out, 42, false);
        let nodes: Vec<_> = wf.as_object().unwrap().values().collect();
        assert!(nodes
            .iter()
            .any(|n| n["class_type"] == "KandinskyImageSRScheduler"));
        assert!(!nodes
            .iter()
            .any(|n| n["class_type"] == "CheckpointLoaderSimple"));
    }
}
