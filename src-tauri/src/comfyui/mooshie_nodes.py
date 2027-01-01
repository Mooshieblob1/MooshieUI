"""
MooshieUI custom nodes — lightweight face detection + in-memory image output.
Replaces the heavyweight Impact Pack dependency with a focused implementation.
"""

import base64
import io
import json
import re
import struct
import torch
import numpy as np

import comfy.sample
import comfy.samplers
import comfy.sd
import comfy.utils
import comfy.model_management
import folder_paths
import latent_preview
import os

# Register the "ultralytics" model folder if not already known to ComfyUI.
# Models go into ComfyUI/models/ultralytics/ (e.g. face_yolov8m.pt).
_ultralytics_dir = os.path.join(folder_paths.models_dir, "ultralytics")
os.makedirs(_ultralytics_dir, exist_ok=True)
folder_paths.add_model_folder_path("ultralytics", _ultralytics_dir)


def _detailer_target_size(crop_h, crop_w, guide_size, max_size=1536, align=8):
    """Compute aligned target size without downscaling crops larger than guide_size."""
    crop_max = max(crop_h, crop_w)
    target_max = max(guide_size, min(crop_max, max_size))
    scale = target_max / crop_max
    new_h = max(align, round(crop_h * scale / align) * align)
    new_w = max(align, round(crop_w * scale / align) * align)
    return new_h, new_w


def _resize_bhwc(img, target_h, target_w):
    """Resize a BHWC image tensor using area for downscaling and clamped bicubic for upscaling."""
    _, src_h, src_w, _ = img.shape
    if src_h == target_h and src_w == target_w:
        return img
    nchw = img.permute(0, 3, 1, 2)
    if target_h < src_h or target_w < src_w:
        out = torch.nn.functional.interpolate(nchw, size=(target_h, target_w), mode="area")
    else:
        out = torch.nn.functional.interpolate(
            nchw, size=(target_h, target_w), mode="bicubic", align_corners=False
        )
    return out.permute(0, 2, 3, 1).clamp(0, 1)


class MooshieFaceDetailer:
    """Detect faces with YOLOv8, crop each to guide_size, re-denoise, composite back."""

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "image": ("IMAGE",),
                "model": ("MODEL",),
                "vae": ("VAE",),
                "positive": ("CONDITIONING",),
                "negative": ("CONDITIONING",),
                "detector_model": (folder_paths.get_filename_list("ultralytics"),),
                "seed": ("INT", {"default": 0, "min": 0, "max": 0xFFFFFFFFFFFFFFFF}),
                "steps": ("INT", {"default": 20, "min": 1, "max": 100}),
                "cfg": ("FLOAT", {"default": 7.0, "min": 0.0, "max": 100.0, "step": 0.1}),
                "sampler_name": (comfy.samplers.KSampler.SAMPLERS,),
                "scheduler": (comfy.samplers.KSampler.SCHEDULERS,),
                "denoise": ("FLOAT", {"default": 0.4, "min": 0.0, "max": 1.0, "step": 0.05}),
                "guide_size": ("INT", {"default": 512, "min": 64, "max": 2048, "step": 64}),
                "bbox_threshold": ("FLOAT", {"default": 0.5, "min": 0.0, "max": 1.0, "step": 0.05}),
                "bbox_padding": ("FLOAT", {"default": 1.5, "min": 1.0, "max": 4.0, "step": 0.1}),
                "feather": ("INT", {"default": 20, "min": 0, "max": 100}),
                "max_faces": ("INT", {"default": 0, "min": 0, "max": 100}),
            },
            "optional": {
                "use_seg_mask": ("BOOLEAN", {"default": True}),
                "color_match": ("BOOLEAN", {"default": True}),
                "max_face_ratio": ("FLOAT", {"default": 0.0, "min": 0.0, "max": 1.0, "step": 0.05}),
                "fixed_box_json": ("STRING", {"default": ""}),
                "fixed_mask_b64": ("STRING", {"default": ""}),
            },
        }

    RETURN_TYPES = ("IMAGE",)
    FUNCTION = "process"
    CATEGORY = "mooshie"

    def process(
        self,
        image,
        model,
        vae,
        positive,
        negative,
        detector_model,
        seed,
        steps,
        cfg,
        sampler_name,
        scheduler,
        denoise,
        guide_size,
        bbox_threshold,
        bbox_padding,
        feather,
        max_faces=0,
        use_seg_mask=True,
        color_match=True,
        max_face_ratio=0.0,
        fixed_box_json="",
        fixed_mask_b64="",
    ):
        fixed_box_spec = (fixed_box_json or "").strip()
        yolo = None
        if not fixed_box_spec:
            from ultralytics import YOLO

            model_path = folder_paths.get_full_path("ultralytics", detector_model)
            if model_path is None:
                print(f"[MooshieFaceDetailer] Model not found: {detector_model}")
                return (image,)

            yolo = YOLO(model_path)

        B, H, W, C = image.shape
        result = image.clone()

        for b in range(B):
            frame = image[b].cpu().numpy()
            if np.isnan(frame).any():
                print(f"[MooshieFaceDetailer] WARNING: NaN values detected in input image batch {b}, replacing with zeros")
                frame = np.nan_to_num(frame, nan=0.0)
            img_np = (frame * 255).astype(np.uint8)

            items = []
            if fixed_box_spec:
                try:
                    coords = json.loads(fixed_box_spec)
                    if isinstance(coords, list) and len(coords) == 4:
                        box_tuple = tuple(int(v) for v in coords)
                        seg_mask = (
                            self._decode_mask_b64(fixed_mask_b64, box_tuple, H, W, image.device)
                            if use_seg_mask
                            else None
                        )
                        items.append((box_tuple, seg_mask))
                except Exception as exc:
                    print(f"[MooshieFaceDetailer] Invalid fixed_box_json '{fixed_box_spec}': {exc}")
                    continue
            else:
                detections = yolo(img_np, verbose=False)
                if not detections or len(detections[0].boxes) == 0:
                    continue

                raw_boxes = detections[0].boxes
                seg_data = (
                    detections[0].masks.data
                    if (use_seg_mask and getattr(detections[0], "masks", None) is not None)
                    else None
                )
                candidates = [
                    (orig_idx, box)
                    for orig_idx, box in enumerate(raw_boxes)
                    if box.conf[0].item() >= bbox_threshold
                ]
                if max_faces > 0 and len(candidates) > max_faces:
                    candidates = sorted(
                        candidates, key=lambda pair: pair[1].conf[0].item(), reverse=True
                    )[:max_faces]

                for orig_idx, box in candidates:
                    x1, y1, x2, y2 = box.xyxy[0].cpu().int().tolist()
                    seg_mask = None
                    if seg_data is not None and orig_idx < len(seg_data):
                        m = torch.nn.functional.interpolate(
                            seg_data[orig_idx][None, None].float().to(image.device),
                            size=(H, W),
                            mode="bilinear",
                            align_corners=False,
                        )[0, 0]
                        seg_mask = (m > 0.5).float()
                    items.append(((x1, y1, x2, y2), seg_mask))

            if not items:
                continue

            short_side = min(W, H)
            for idx, ((x1, y1, x2, y2), self_full_mask) in enumerate(items):
                bw, bh = x2 - x1, y2 - y1
                if bw <= 0 or bh <= 0:
                    continue
                if max_face_ratio > 0.0 and short_side > 0 and (max(bw, bh) / short_side) >= max_face_ratio:
                    continue

                # Expand bbox with padding factor
                cx, cy = (x1 + x2) / 2, (y1 + y2) / 2
                size = max(bw, bh) * max(1.0, bbox_padding)

                cx1 = max(0, int(cx - size / 2))
                cy1 = max(0, int(cy - size / 2))
                cx2 = min(W, int(cx + size / 2))
                cy2 = min(H, int(cy + size / 2))

                crop_h = cy2 - cy1
                crop_w = cx2 - cx1
                if crop_h < 8 or crop_w < 8:
                    continue

                # Crop from current result
                crop = result[b : b + 1, cy1:cy2, cx1:cx2, :].clone()

                # Resize without downscaling crops that already exceed guide_size
                new_h, new_w = _detailer_target_size(crop_h, crop_w, guide_size, align=8)
                resized = _resize_bhwc(crop, new_h, new_w)

                # Create feathered mask (canvas-edge aware; segmentation silhouette when available).
                fade_left = cx1 > 0
                fade_right = cx2 < W
                fade_top = cy1 > 0
                fade_bottom = cy2 < H
                if use_seg_mask and self_full_mask is not None:
                    self_core = self_full_mask[cy1:cy2, cx1:cx2]
                    grow = max(8, min(28, feather // 2))
                    work = torch.nn.functional.max_pool2d(
                        self_core[None, None],
                        kernel_size=grow * 2 + 1,
                        stride=1,
                        padding=grow,
                    )[0, 0]
                    for j, (_, other_full_mask) in enumerate(items):
                        if j != idx and other_full_mask is not None:
                            other_core = other_full_mask[cy1:cy2, cx1:cx2]
                            work = torch.where(
                                (other_core > 0.5) & (self_core <= 0.5),
                                torch.zeros_like(work),
                                work,
                            )
                    blur_radius = max(1, min(max(8, feather), min(crop_h, crop_w) // 3))
                    seg_alpha = MooshieSegmentDetailer._blur_mask(work, blur_radius)
                    masked_feather = min(max(feather, 12), min(crop_h, crop_w) // 3)
                    border_mask = self._make_feathered_mask(
                        crop_h,
                        crop_w,
                        masked_feather,
                        image.device,
                        fade_left=fade_left,
                        fade_right=fade_right,
                        fade_top=fade_top,
                        fade_bottom=fade_bottom,
                    )
                    mask = (border_mask * seg_alpha).clamp(0, 1)
                else:
                    pixel_feather = max(feather, min(crop_h, crop_w) // 6)
                    mask = self._make_feathered_mask(
                        crop_h,
                        crop_w,
                        pixel_feather,
                        image.device,
                        fade_left=fade_left,
                        fade_right=fade_right,
                        fade_top=fade_top,
                        fade_bottom=fade_bottom,
                    )

                # VAE encode
                latent = vae.encode(resized[:, :, :, :3])
                latent = comfy.sample.fix_empty_latent_channels(model, latent)

                # Sample — no noise_mask so the entire crop is denoised uniformly.
                # The pixel-space feathered blend handles the transition to the original.
                face_seed = seed + b + idx
                noise = comfy.sample.prepare_noise(latent, face_seed)
                callback = latent_preview.prepare_callback(model, steps)
                samples = comfy.sample.sample(
                    model,
                    noise,
                    steps,
                    cfg,
                    sampler_name,
                    scheduler,
                    positive,
                    negative,
                    latent,
                    denoise=denoise,
                    force_full_denoise=True,
                    callback=callback,
                    disable_pbar=False,
                    seed=face_seed,
                )

                # VAE decode
                decoded = vae.decode(samples)
                # Video VAEs (WanVAE etc.) return 5D [B,T,H,W,C] — flatten to 4D
                if decoded.ndim == 5:
                    decoded = decoded.reshape(
                        -1, decoded.shape[-3], decoded.shape[-2], decoded.shape[-1]
                    )

                # Resize back to original crop size
                back = _resize_bhwc(decoded, crop_h, crop_w)

                original_crop = result[b : b + 1, cy1:cy2, cx1:cx2, :]
                if color_match:
                    back = self._match_crop_color(original_crop, back, mask)

                # Blend mask is already at original crop resolution
                blend_mask = mask.unsqueeze(0).unsqueeze(-1)  # [1, H, W, 1]

                # Composite: denoised * mask + original * (1 - mask)
                blended = back * blend_mask + original_crop * (1 - blend_mask)
                result[b : b + 1, cy1:cy2, cx1:cx2, :] = blended.clamp(0, 1)

        return (result,)

    @staticmethod
    def _decode_mask_b64(mask_b64, bbox, H, W, device):
        spec = (mask_b64 or "").strip()
        if not spec:
            return None
        try:
            from PIL import Image as PILImage

            rx1, ry1, rx2, ry2 = bbox
            rw = max(0, rx2 - rx1)
            rh = max(0, ry2 - ry1)
            if rw <= 0 or rh <= 0:
                return None
            raw = base64.b64decode(spec)
            pil = PILImage.open(io.BytesIO(raw)).convert("L")
            if pil.size != (rw, rh):
                pil = pil.resize((rw, rh), PILImage.BILINEAR)
            arr = np.asarray(pil, dtype=np.float32) / 255.0
            full = torch.zeros((H, W), dtype=torch.float32, device=device)
            ox1 = max(0, rx1)
            oy1 = max(0, ry1)
            ox2 = min(W, rx2)
            oy2 = min(H, ry2)
            if ox2 > ox1 and oy2 > oy1:
                sub = arr[(oy1 - ry1) : (oy2 - ry1), (ox1 - rx1) : (ox2 - rx1)]
                full[oy1:oy2, ox1:ox2] = torch.from_numpy(sub).to(device).clamp(0.0, 1.0)
            return full
        except Exception as exc:
            print(f"[MooshieFaceDetailer] Failed to decode fixed_mask_b64: {exc}")
            return None

    @staticmethod
    def _match_crop_color(original_crop, repainted_crop, mask_2d):
        """Match repainted RGB exposure and tone to original pixels in the seam ring."""
        orig = original_crop[0, :, :, :3]
        rep = repainted_crop[0, :, :, :3]
        h, w, _ = orig.shape
        ring = (mask_2d >= 0.05) & (mask_2d <= 0.6)
        if int(ring.sum().item()) < 16:
            bx = max(2, min(w // 2, w // 7))
            by = max(2, min(h // 2, h // 7))
            ring = torch.zeros((h, w), dtype=torch.bool, device=mask_2d.device)
            ring[:by, :] = True
            ring[-by:, :] = True
            ring[:, :bx] = True
            ring[:, -bx:] = True
        if int(ring.sum().item()) < 4:
            return repainted_crop

        matched = rep.clone()
        bias_cap = 24.0 / 255.0
        std_floor = 1.0 / 255.0
        for c in range(3):
            o_vals = orig[:, :, c][ring]
            r_vals = rep[:, :, c][ring]
            mean_o = o_vals.mean()
            mean_r = r_vals.mean()
            std_o = o_vals.std(unbiased=False)
            std_r = r_vals.std(unbiased=False)
            if std_r.item() > std_floor:
                gain = torch.clamp(std_o / std_r, 0.8, 1.25)
            else:
                gain = torch.tensor(1.0, dtype=orig.dtype, device=orig.device)
            bias = torch.clamp(mean_o - gain * mean_r, -bias_cap, bias_cap)
            matched[:, :, c] = (rep[:, :, c] * gain + bias).clamp(0.0, 1.0)
        out = repainted_crop.clone()
        out[0, :, :, :3] = matched
        return out

    @staticmethod
    def _make_feathered_mask(
        h,
        w,
        feather,
        device,
        fade_left=True,
        fade_right=True,
        fade_top=True,
        fade_bottom=True,
    ):
        """Create a mask that's 1.0 in the center and fades to 0.0 at interior edges.

        Uses a cosine falloff per interior edge while preserving edges that
        touch the canvas border at 1.0.
        """
        v = torch.ones(h, dtype=torch.float32, device=device)
        u = torch.ones(w, dtype=torch.float32, device=device)
        if feather <= 0:
            return v.unsqueeze(1) * u.unsqueeze(0)

        vf = min(feather, h // 3)
        if vf > 0 and (fade_top or fade_bottom):
            vramp = 0.5 * (1.0 - torch.cos(torch.linspace(0, torch.pi, vf, device=device)))
            if fade_top:
                v[:vf] = vramp
            if fade_bottom:
                v[-vf:] = torch.minimum(v[-vf:], vramp.flip(0))

        uf = min(feather, w // 3)
        if uf > 0 and (fade_left or fade_right):
            uramp = 0.5 * (1.0 - torch.cos(torch.linspace(0, torch.pi, uf, device=device)))
            if fade_left:
                u[:uf] = uramp
            if fade_right:
                u[-uf:] = torch.minimum(u[-uf:], uramp.flip(0))

        return v.unsqueeze(1) * u.unsqueeze(0)


class MooshieSegmentDetailer:
    """Detect a region by text (CLIPSeg) or YOLO model, re-denoise it with its
    own conditioning, and composite back using the (grown + blurred) detected
    mask — SwarmUI-style <segment:...> refinement."""

    CLIPSEG_REPO = "CIDAS/clipseg-rd64-refined"

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "image": ("IMAGE",),
                "model": ("MODEL",),
                "vae": ("VAE",),
                "positive": ("CONDITIONING",),
                "negative": ("CONDITIONING",),
                "detection": ("STRING", {"default": ""}),
                "seed": ("INT", {"default": 0, "min": 0, "max": 0xFFFFFFFFFFFFFFFF}),
                "steps": ("INT", {"default": 20, "min": 1, "max": 100}),
                "cfg": ("FLOAT", {"default": 7.0, "min": 0.0, "max": 100.0, "step": 0.1}),
                "sampler_name": (comfy.samplers.KSampler.SAMPLERS,),
                "scheduler": (comfy.samplers.KSampler.SCHEDULERS,),
                "denoise": ("FLOAT", {"default": 0.6, "min": 0.0, "max": 1.0, "step": 0.05}),
                "guide_size": ("INT", {"default": 512, "min": 64, "max": 2048, "step": 64}),
                "threshold": ("FLOAT", {"default": 0.5, "min": 0.0, "max": 1.0, "step": 0.05}),
                "mask_grow": ("INT", {"default": 16, "min": 0, "max": 256}),
                "mask_blur": ("INT", {"default": 8, "min": 0, "max": 64}),
            }
        }

    RETURN_TYPES = ("IMAGE",)
    FUNCTION = "process"
    CATEGORY = "mooshie"

    def process(
        self,
        image,
        model,
        vae,
        positive,
        negative,
        detection,
        seed,
        steps,
        cfg,
        sampler_name,
        scheduler,
        denoise,
        guide_size,
        threshold,
        mask_grow,
        mask_blur,
    ):
        detection = (detection or "").strip()
        if not detection:
            return (image,)

        B, H, W, C = image.shape
        result = image.clone()

        for b in range(B):
            frame = image[b].cpu().numpy()
            if np.isnan(frame).any():
                frame = np.nan_to_num(frame, nan=0.0)
            img_np = (frame * 255).astype(np.uint8)

            if detection.lower().startswith("yolo-"):
                mask = self._yolo_mask(detection[len("yolo-"):], img_np, H, W, threshold)
            else:
                mask = self._clipseg_mask(detection, img_np, H, W, threshold)

            if mask is None or (mask >= threshold).sum().item() < 16:
                print(f"[MooshieSegmentDetailer] No region found for '{detection}' (batch {b})")
                continue

            mask = mask.to(image.device)
            if mask_grow > 0:
                mask = torch.nn.functional.max_pool2d(
                    mask[None, None],
                    kernel_size=mask_grow * 2 + 1,
                    stride=1,
                    padding=mask_grow,
                )[0, 0]
            blurred = self._blur_mask(mask, mask_blur)

            ys, xs = torch.nonzero(blurred > 0.01, as_tuple=True)
            if ys.numel() == 0:
                print(f"[MooshieSegmentDetailer] Mask faded below blend threshold for '{detection}' (batch {b})")
                continue
            pad = 32
            cy1 = max(0, int(ys.min().item()) - pad)
            cy2 = min(H, int(ys.max().item()) + 1 + pad)
            cx1 = max(0, int(xs.min().item()) - pad)
            cx2 = min(W, int(xs.max().item()) + 1 + pad)
            crop_h, crop_w = cy2 - cy1, cx2 - cx1
            if crop_h < 8 or crop_w < 8:
                continue

            crop = result[b : b + 1, cy1:cy2, cx1:cx2, :].clone()

            new_h, new_w = _detailer_target_size(crop_h, crop_w, guide_size, align=8)
            resized = _resize_bhwc(crop, new_h, new_w)

            latent = vae.encode(resized[:, :, :, :3])
            latent = comfy.sample.fix_empty_latent_channels(model, latent)

            noise = comfy.sample.prepare_noise(latent, seed + b)
            callback = latent_preview.prepare_callback(model, steps)
            samples = comfy.sample.sample(
                model,
                noise,
                steps,
                cfg,
                sampler_name,
                scheduler,
                positive,
                negative,
                latent,
                denoise=denoise,
                force_full_denoise=True,
                callback=callback,
                disable_pbar=False,
                seed=seed + b,
            )

            decoded = vae.decode(samples)
            if decoded.ndim == 5:
                decoded = decoded.reshape(
                    -1, decoded.shape[-3], decoded.shape[-2], decoded.shape[-1]
                )

            back = _resize_bhwc(decoded, crop_h, crop_w)

            # Composite with the blurred detected mask so irregular shapes
            # (eyes, hands) blend cleanly — not a rectangular feather.
            blend = blurred[cy1:cy2, cx1:cx2].unsqueeze(0).unsqueeze(-1)
            original_crop = result[b : b + 1, cy1:cy2, cx1:cx2, :]
            result[b : b + 1, cy1:cy2, cx1:cx2, :] = (
                back * blend + original_crop * (1 - blend)
            ).clamp(0, 1)

        return (result,)

    @staticmethod
    def _parse_yolo_name(name):
        """'model.pt-2' -> ('model.pt', 2); 'model.pt' -> ('model.pt', None)."""
        m = re.match(r"^(.+\.(?:pt|onnx))-(\d+)$", name, re.IGNORECASE)
        if m:
            return m.group(1), int(m.group(2))
        return name, None

    def _yolo_mask(self, name, img_np, H, W, threshold):
        """Union mask [H, W] float 0/1 from YOLO detections, or None."""
        from ultralytics import YOLO

        model_name, match_index = self._parse_yolo_name(name.strip())
        model_path = folder_paths.get_full_path("ultralytics", model_name)
        if model_path is None:
            print(f"[MooshieSegmentDetailer] YOLO model not found: {model_name}")
            return None

        yolo = YOLO(model_path)
        detections = yolo(img_np, verbose=False)
        if not detections or len(detections[0].boxes) == 0:
            return None

        boxes = detections[0].boxes
        seg_masks = detections[0].masks.data if detections[0].masks is not None else None

        # Confidence-sorted indices above threshold; -N selects the Nth best match.
        order = sorted(range(len(boxes)), key=lambda i: boxes.conf[i].item(), reverse=True)
        order = [i for i in order if boxes.conf[i].item() >= threshold]
        if not order:
            return None
        if match_index is not None:
            if match_index < 1 or match_index > len(order):
                return None
            order = [order[match_index - 1]]

        mask = torch.zeros((H, W), dtype=torch.float32)
        for i in order:
            if seg_masks is not None:
                m = torch.nn.functional.interpolate(
                    seg_masks[i][None, None].float().cpu(),
                    size=(H, W),
                    mode="bilinear",
                    align_corners=False,
                )[0, 0]
                mask = torch.maximum(mask, (m > 0.5).float())
            else:
                x1, y1, x2, y2 = boxes.xyxy[i].cpu().int().tolist()
                mask[max(0, y1) : min(H, y2), max(0, x1) : min(W, x2)] = 1.0
        return mask

    def _clipseg_mask(self, text, img_np, H, W, threshold):
        """Binary mask [H, W] from CLIPSeg text detection.

        Weights cache under models/clipseg/ (auto-downloaded on first use) and
        are released after each run — no persistent VRAM/RAM residency.
        """
        from transformers import CLIPSegProcessor, CLIPSegForImageSegmentation
        from PIL import Image as PILImage

        cache_dir = os.path.join(folder_paths.models_dir, "clipseg")
        os.makedirs(cache_dir, exist_ok=True)

        processor = CLIPSegProcessor.from_pretrained(self.CLIPSEG_REPO, cache_dir=cache_dir)
        seg_model = CLIPSegForImageSegmentation.from_pretrained(
            self.CLIPSEG_REPO, cache_dir=cache_dir
        )
        try:
            pil = PILImage.fromarray(img_np)
            inputs = processor(text=[text], images=[pil], return_tensors="pt")
            with torch.no_grad():
                logits = seg_model(**inputs).logits
            heat = torch.sigmoid(logits.float())
            if heat.ndim == 3:
                heat = heat[0]
            mask = torch.nn.functional.interpolate(
                heat[None, None], size=(H, W), mode="bilinear", align_corners=False
            )[0, 0]
            max_heat = mask.max().item()
            mean_heat = mask.mean().item()
            pixels_above = int((mask >= threshold).sum().item())
            print(
                f"[MooshieSegmentDetailer] CLIPSeg '{text}': "
                f"max={max_heat:.3f} mean={mean_heat:.3f} threshold={threshold:.3f} "
                f"pixels_above={pixels_above}"
            )
            # Return soft sigmoid values [0,1] — the threshold gates existence only;
            # soft values let both eyes (or any bilateral feature) blend proportionally
            # to confidence rather than the brighter one winning exclusively.
            return mask
        finally:
            del seg_model, processor

    @staticmethod
    def _blur_mask(mask, radius):
        """Approximate gaussian blur with 3 box blurs (replicate-padded avg_pool)."""
        if radius <= 0:
            return mask.clamp(0, 1)
        k = radius * 2 + 1
        m = mask[None, None]
        for _ in range(3):
            m = torch.nn.functional.avg_pool2d(
                torch.nn.functional.pad(m, (radius, radius, radius, radius), mode="replicate"),
                kernel_size=k,
                stride=1,
            )
        return m[0, 0].clamp(0, 1)


class MooshieMaskDetailer:
    """Re-detail a painted area: grow the mask, crop around it at crop_factor
    times its box, detail the crop at guide_size and blend it back through the
    feathered mask. The Moody Moss workflow's "Detail Anything" pass, without
    the Impact Pack SEGS nodes it was built with."""

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "image": ("IMAGE",),
                "mask": ("MASK",),
                "model": ("MODEL",),
                "vae": ("VAE",),
                "positive": ("CONDITIONING",),
                "negative": ("CONDITIONING",),
                "seed": ("INT", {"default": 0, "min": 0, "max": 0xFFFFFFFFFFFFFFFF}),
                "steps": ("INT", {"default": 20, "min": 1, "max": 100}),
                "cfg": ("FLOAT", {"default": 1.0, "min": 0.0, "max": 100.0, "step": 0.1}),
                "sampler_name": (comfy.samplers.KSampler.SAMPLERS,),
                "scheduler": (comfy.samplers.KSampler.SCHEDULERS,),
                "denoise": ("FLOAT", {"default": 0.45, "min": 0.0, "max": 1.0, "step": 0.01}),
                "guide_size": ("INT", {"default": 1440, "min": 64, "max": 2048, "step": 8}),
                "crop_factor": ("FLOAT", {"default": 6.1, "min": 1.0, "max": 10.0, "step": 0.1}),
                "mask_dilation": ("INT", {"default": 8, "min": 0, "max": 256}),
                "feather": ("INT", {"default": 16, "min": 0, "max": 100}),
            }
        }

    RETURN_TYPES = ("IMAGE",)
    FUNCTION = "process"
    CATEGORY = "mooshie"

    def process(
        self,
        image,
        mask,
        model,
        vae,
        positive,
        negative,
        seed,
        steps,
        cfg,
        sampler_name,
        scheduler,
        denoise,
        guide_size,
        crop_factor,
        mask_dilation,
        feather,
    ):
        B, H, W, C = image.shape
        result = image.clone()
        if mask.ndim == 2:
            mask = mask.unsqueeze(0)
        mask = torch.nn.functional.interpolate(
            mask[:, None].float(), size=(H, W), mode="bilinear", align_corners=False
        )[:, 0].to(image.device)

        for b in range(B):
            area = (mask[min(b, mask.shape[0] - 1)] > 0.5).float()
            if mask_dilation > 0:
                area = torch.nn.functional.max_pool2d(
                    area[None, None],
                    kernel_size=mask_dilation * 2 + 1,
                    stride=1,
                    padding=mask_dilation,
                )[0, 0]
            ys, xs = torch.nonzero(area > 0.5, as_tuple=True)
            if ys.numel() < 16:
                print(f"[MooshieMaskDetailer] Nothing painted (batch {b})")
                continue

            # Crop region: the painted box grown crop_factor times around its centre.
            y1, y2 = int(ys.min().item()), int(ys.max().item()) + 1
            x1, x2 = int(xs.min().item()), int(xs.max().item()) + 1
            cy, cx = (y1 + y2) / 2, (x1 + x2) / 2
            half_h = (y2 - y1) * crop_factor / 2
            half_w = (x2 - x1) * crop_factor / 2
            cy1, cy2 = max(0, int(cy - half_h)), min(H, int(cy + half_h))
            cx1, cx2 = max(0, int(cx - half_w)), min(W, int(cx + half_w))
            crop_h, crop_w = cy2 - cy1, cx2 - cx1
            if crop_h < 8 or crop_w < 8:
                continue

            blend = MooshieSegmentDetailer._blur_mask(area, feather)[cy1:cy2, cx1:cx2]
            crop = result[b : b + 1, cy1:cy2, cx1:cx2, :].clone()

            new_h, new_w = _detailer_target_size(crop_h, crop_w, guide_size, align=16)
            resized = _resize_bhwc(crop, new_h, new_w)

            latent = {"samples": vae.encode(resized[:, :, :, :3])}
            latent["samples"] = comfy.sample.fix_empty_latent_channels(model, latent["samples"])
            # Only the painted area is re-noised; the crop around it gives context.
            noise_mask = torch.nn.functional.interpolate(
                blend[None, None], size=(new_h, new_w), mode="bilinear", align_corners=False
            )

            noise = comfy.sample.prepare_noise(latent["samples"], seed + b)
            callback = latent_preview.prepare_callback(model, steps)
            samples = comfy.sample.sample(
                model,
                noise,
                steps,
                cfg,
                sampler_name,
                scheduler,
                positive,
                negative,
                latent["samples"],
                denoise=denoise,
                noise_mask=noise_mask,
                force_full_denoise=True,
                callback=callback,
                disable_pbar=False,
                seed=seed + b,
            )

            decoded = vae.decode(samples)
            if decoded.ndim == 5:
                decoded = decoded.reshape(-1, decoded.shape[-3], decoded.shape[-2], decoded.shape[-1])
            back = _resize_bhwc(decoded, crop_h, crop_w).to(result.device)

            weight = blend.unsqueeze(0).unsqueeze(-1)
            original_crop = result[b : b + 1, cy1:cy2, cx1:cx2, :]
            result[b : b + 1, cy1:cy2, cx1:cx2, :] = (
                back[..., : original_crop.shape[-1]] * weight + original_crop * (1 - weight)
            ).clamp(0, 1)

        return (result,)


class MooshieSkinContrast:
    """Blend a 1x skin contrast model over the image. The weights (brigadeiro's
    1xSkinContrast-High-SuperUltraCompact, CC0-1.0) ship next to this file, so
    nothing has to be downloaded."""

    WEIGHTS = "skin_contrast_1x.safetensors"
    _model = None

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "image": ("IMAGE",),
                "strength": ("FLOAT", {"default": 0.2, "min": 0.0, "max": 1.0, "step": 0.01}),
            }
        }

    RETURN_TYPES = ("IMAGE",)
    FUNCTION = "process"
    CATEGORY = "mooshie"

    @classmethod
    def _load(cls):
        if cls._model is None:
            from spandrel import ModelLoader

            path = os.path.join(os.path.dirname(os.path.abspath(__file__)), cls.WEIGHTS)
            state_dict = comfy.utils.load_torch_file(path, safe_load=True)
            cls._model = ModelLoader().load_from_state_dict(state_dict).eval()
        return cls._model

    def process(self, image, strength):
        if strength <= 0:
            return (image,)
        descriptor = self._load()
        device = comfy.model_management.get_torch_device()
        descriptor.to(device)
        alpha = image[..., 3:] if image.shape[-1] == 4 else None
        pixels = image[..., :3].movedim(-1, -3)
        out = torch.empty_like(pixels)
        tile = 512
        try:
            with torch.no_grad():
                for b in range(pixels.shape[0]):
                    while True:
                        try:
                            out[b : b + 1] = comfy.utils.tiled_scale(
                                pixels[b : b + 1].to(device),
                                lambda a: descriptor(a.float()),
                                tile_x=tile,
                                tile_y=tile,
                                overlap=32,
                                upscale_amount=descriptor.scale,
                                output_device=out.device,
                            ).to(out.dtype)
                            break
                        except Exception as e:
                            comfy.model_management.raise_non_oom(e)
                            tile //= 2
                            if tile < 128:
                                raise
        finally:
            descriptor.to("cpu")
        contrasted = out.clamp(0, 1).movedim(-3, -1)
        blended = (image[..., :3] * (1 - strength) + contrasted * strength).clamp(0, 1)
        if alpha is not None:
            blended = torch.cat((blended, alpha), dim=-1)
        return (blended,)


class MooshieSaveImage:
    """Output node that keeps images in RAM and sends them over WebSocket.

    Inspired by SwarmUI's approach — avoids the disk round-trip that ComfyUI's
    built-in SaveImage performs (write → re-read → HTTP serve → delete).
    Benefits: no drive I/O, lower latency, no data-leak from temp files on disk.
    """

    MOOSHIE_EVENT_TYPE = 100  # custom binary WS event type
    MOOSHIE_CONTROLNET_PREPROCESSOR_EVENT_TYPE = 101
    # Format sub-types packed into the first 4 bytes after the event type header.
    # The Rust WebSocket handler reads this to tell the frontend what it received.
    FMT_PNG_8 = 1        # 8-bit PNG  (uint8,  standard)
    FMT_PNG_16 = 2       # 16-bit PNG (uint16, higher precision for post-processing)
    FMT_RAW_RGBA8 = 3    # 8-bit RGBA raw pixels  + 8-byte geometry header
    FMT_RAW_RGBA16 = 4   # 16-bit RGBA raw pixels + 8-byte geometry header (native endian)
    FMT_RAW_RGBA8_WEBP = 5  # 8-bit RGBA raw pixels, encoded to lossless WebP in Rust

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "images": ("IMAGE",),
            },
            "optional": {
                "bit_depth": (["8bit", "16bit"], {"default": "8bit"}),
                "output_format": (["png", "jxl_raw", "webp_raw"], {"default": "png"}),
                "output_role": (["final", "controlnet_preprocessor"], {"default": "final"}),
            },
        }

    RETURN_TYPES = ()
    OUTPUT_NODE = True
    FUNCTION = "save_images"
    CATEGORY = "mooshie"
    DESCRIPTION = (
        "Sends images directly over WebSocket instead of writing to disk. "
        "Supports 8/16-bit PNG (default) and raw RGBA (encoded to JPEG XL "
        "in the Tauri backend when output_format=jxl_raw, or lossless WebP "
        "when output_format=webp_raw)."
    )

    def save_images(self, images, bit_depth="8bit", output_format="png", output_role="final"):
        from server import PromptServer

        server = PromptServer.instance
        # WebP is 8-bit only (the container has no 16-bit sample format), so the
        # raw payload is always packed at 8 bits regardless of the bit_depth input.
        want_webp = (output_format == "webp_raw")
        want_raw = want_webp or (output_format == "jxl_raw")
        event_type = self.MOOSHIE_CONTROLNET_PREPROCESSOR_EVENT_TYPE if output_role == "controlnet_preprocessor" else self.MOOSHIE_EVENT_TYPE

        for i in range(images.shape[0]):
            frame = images[i].cpu().numpy()
            if np.isnan(frame).any():
                print(f"[MooshieSaveImage] WARNING: NaN values in output image {i} — VAE may have failed (VRAM pressure?). Replacing NaN with black.")
                frame = np.nan_to_num(frame, nan=0.0)
                images[i] = torch.from_numpy(frame).to(images.device)

            # Detect all-black output — common after VRAM corruption from rapid
            # interrupts on Blackwell GPUs with cudaMallocAsync.
            if frame.max() < 1e-6:
                print(f"[MooshieSaveImage] WARNING: Output image {i} is all-black (max pixel={frame.max():.2e}). "
                      "This usually means VRAM was corrupted by rapid generation interrupts. "
                      "Try generating again — the models will be reloaded cleanly.")

            if want_webp:
                _, image_bytes = self._encode_raw(frame, "8bit")
                fmt_tag = self.FMT_RAW_RGBA8_WEBP
            elif want_raw:
                fmt_tag, image_bytes = self._encode_raw(frame, bit_depth)
            elif bit_depth == "16bit":
                fmt_tag = self.FMT_PNG_16
                image_bytes = self._encode_16bit(images[i])
            else:
                fmt_tag = self.FMT_PNG_8
                image_bytes = self._encode_png_8bit(frame)

            # Payload: format_tag (4 bytes BE) + image data
            payload = struct.pack(">I", fmt_tag) + image_bytes
            server.send_sync(event_type, payload)

        return {"ui": {"images": []}}

    @staticmethod
    def _to_rgba(pixels, opaque):
        """Pack an HxWxC array (C = 3 or 4) as HxWx4, keeping a 4th channel
        when the image has one and filling alpha with ``opaque`` otherwise."""
        h, w, c = pixels.shape
        if c == 4:
            return np.ascontiguousarray(pixels)
        rgba = np.full((h, w, 4), opaque, dtype=pixels.dtype)
        rgba[:, :, :3] = pixels[:, :, :3]
        return rgba

    @classmethod
    def _encode_png_8bit(cls, frame):
        from PIL import Image

        img_np = (255.0 * frame).clip(0, 255).astype(np.uint8)
        # Output RGBA so the PNG has an alpha channel: the model's own alpha
        # when it made one (Ming-Image, Qwen-Image 2.1), else opaque.
        img = Image.fromarray(cls._to_rgba(img_np, 255), "RGBA")
        buf = io.BytesIO()
        img.save(buf, format="PNG")
        return buf.getvalue()

    @classmethod
    def _encode_raw(cls, frame, bit_depth):
        """Pack raw RGBA pixels (no compression) for JXL encoding in Rust.

        Header (8 bytes, big-endian fixed layout):
            width   u16
            height  u16
            channels u8   (always 4 — RGBA)
            depth    u8   (8 or 16)
            reserved u16  (zero)

        Payload: tightly packed RGBA bytes, row-major. 16-bit samples are
        native-endian u16 pairs (matches `zune-jpegxl`'s expected layout).
        """
        h, w, _ = frame.shape
        if w > 0xFFFF or h > 0xFFFF:
            raise ValueError(
                f"MooshieSaveImage raw path only supports <=65535 px per side, got {w}x{h}"
            )

        if bit_depth == "16bit":
            fmt_tag = cls.FMT_RAW_RGBA16
            rgba = cls._to_rgba((65535.0 * frame).clip(0, 65535).astype(np.uint16), 0xFFFF)
            depth = 16
            pixels = rgba.tobytes()  # native endian, matches zune-jpegxl 16-bit input
        else:
            fmt_tag = cls.FMT_RAW_RGBA8
            rgba = cls._to_rgba((255.0 * frame).clip(0, 255).astype(np.uint8), 255)
            depth = 8
            pixels = rgba.tobytes()

        header = struct.pack(">HHBBH", w, h, 4, depth, 0)
        return fmt_tag, header + pixels

    @staticmethod
    def _encode_16bit(image_tensor):
        """Encode a float32 image tensor as a 16-bit RGB PNG.

        Uses OpenCV when available (fast, correct colour order).
        Falls back to a pure-Python PNG writer (zlib + struct) otherwise.
        """
        arr = np.nan_to_num(image_tensor.cpu().numpy(), nan=0.0)
        arr = (65535.0 * arr).clip(0, 65535).astype(np.uint16)
        # Keep a model-made alpha channel (RGBA, colour type 6); plain RGB
        # images stay 16-bit RGB (colour type 2) as before.
        has_alpha = arr.shape[-1] == 4
        if not has_alpha:
            arr = np.ascontiguousarray(arr[:, :, :3])

        try:
            import cv2
            # OpenCV expects BGR(A); our tensor is RGB(A)
            bgr = cv2.cvtColor(arr, cv2.COLOR_RGBA2BGRA if has_alpha else cv2.COLOR_RGB2BGR)
            ok, encoded = cv2.imencode(".png", bgr)
            if ok and encoded is not None:
                return encoded.tobytes()
        except ImportError:
            pass

        # Pure-Python fallback: write a valid 16-bit RGB(A) PNG using zlib.
        # PIL cannot write 16-bit RGB, so we build the PNG manually.
        import zlib

        h, w, _ = arr.shape
        # Convert to big-endian (PNG stores 16-bit values as BE)
        arr_be = arr.astype(">u2")

        # Build raw image data: each row = filter_byte(0) + 6 or 8 bytes per pixel
        raw_rows = []
        for y in range(h):
            raw_rows.append(b"\x00")  # filter: none
            raw_rows.append(arr_be[y].tobytes())
        raw_data = b"".join(raw_rows)
        compressed = zlib.compress(raw_data)

        def _png_chunk(chunk_type, data):
            chunk = chunk_type + data
            crc = zlib.crc32(chunk) & 0xFFFFFFFF
            return struct.pack(">I", len(data)) + chunk + struct.pack(">I", crc)

        buf = io.BytesIO()
        buf.write(b"\x89PNG\r\n\x1a\n")  # PNG signature
        # IHDR: width, height, bit_depth=16, color_type=6 (RGBA) or 2 (RGB)
        ihdr_data = struct.pack(">IIBBBBB", w, h, 16, 6 if has_alpha else 2, 0, 0, 0)
        buf.write(_png_chunk(b"IHDR", ihdr_data))
        buf.write(_png_chunk(b"IDAT", compressed))
        buf.write(_png_chunk(b"IEND", b""))
        return buf.getvalue()

    @classmethod
    def IS_CHANGED(cls, images, bit_depth="8bit", output_format="png", output_role="final"):
        # Always re-execute — output nodes should never be cached.
        return float("nan")


MOOSHIE_VIDEO_EVENT_TYPE = 102


class MooshieSaveVideo:
    """Save a VIDEO to ComfyUI's output directory and notify the Mooshie
    backend over the client WebSocket (binary event 102) with absolute file
    paths, so Rust can move the mp4 into the gallery without shuttling the
    encoded bytes through the socket. Also writes a poster WebP of frame 0
    next to the mp4 for thumbnail serving.
    """

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "video": ("VIDEO",),
            },
            "optional": {
                "filename_prefix": ("STRING", {"default": "mooshie_video"}),
                "draft_id": ("STRING", {"default": ""}),
                # SwarmUI-shaped JSON built by templates/video.rs. Optional so a
                # workflow from an older MooshieUI still validates.
                "metadata_json": ("STRING", {"default": "", "multiline": True}),
            },
        }

    RETURN_TYPES = ()
    OUTPUT_NODE = True
    FUNCTION = "save_video"
    CATEGORY = "mooshie"
    DESCRIPTION = "Saves the video as mp4 with a poster frame and notifies MooshieUI over WebSocket."

    def save_video(self, video, filename_prefix="mooshie_video", metadata_json="", draft_id=""):
        from PIL import Image
        from comfy_api.latest import Types
        from server import PromptServer

        # A raised exception in a node kills the whole prompt, so every step that
        # touches metadata is guarded and degrades to saving without it.
        params = None
        if metadata_json:
            try:
                parsed = json.loads(metadata_json)
                if isinstance(parsed, dict):
                    params = parsed
            except Exception:
                params = None

        width, height = video.get_dimensions()
        full_output_folder, filename, counter, _subfolder, _prefix = (
            folder_paths.get_save_image_path(
                filename_prefix, folder_paths.get_output_directory(), width, height
            )
        )
        video_file = f"{filename}_{counter:05}_.mp4"
        video_path = os.path.join(full_output_folder, video_file)
        # `metadata` values are json.dumps'd by save_to, so this has to be the
        # parsed dict: handing it the original string would double-encode it.
        # The key is `comment` because that is the one mdta key a remux without
        # `-movflags use_metadata_tags` still carries.
        try:
            if params is not None:
                video.save_to(
                    video_path,
                    format=Types.VideoContainer("mp4"),
                    codec="auto",
                    metadata={"comment": params},
                )
            else:
                video.save_to(
                    video_path, format=Types.VideoContainer("mp4"), codec="auto"
                )
        except Exception:
            video.save_to(video_path, format=Types.VideoContainer("mp4"), codec="auto")

        components = video.get_components()
        frames = components.images
        frame_count = int(frames.shape[0])
        fps = float(components.frame_rate)

        poster_path = os.path.splitext(video_path)[0] + "_poster.webp"
        frame0 = (255.0 * frames[0].cpu().numpy()).clip(0, 255).astype(np.uint8)
        poster = Image.fromarray(frame0[:, :, :3], "RGB")
        poster_kwargs = {"format": "WEBP", "quality": 90}
        if params is not None:
            try:
                # UserComment (0x9286) in the Exif sub-IFD (0x8769), the same
                # carrier the Rust WebP writer uses for still images.
                exif = Image.Exif()
                text = json.dumps(params, ensure_ascii=False)
                exif[0x8769] = {
                    0x9286: b"UNICODE\x00" + text.encode("utf-16-be")
                }
                poster_kwargs["exif"] = exif.tobytes()
            except Exception:
                pass
        try:
            poster.save(poster_path, **poster_kwargs)
        except Exception:
            # Same degradation as the mp4 path above: drop the metadata and
            # save the poster anyway rather than killing the prompt.
            poster_kwargs.pop("exif", None)
            poster.save(poster_path, **poster_kwargs)

        from .h3_drafts import mark_complete
        mark_complete(draft_id)
        payload = json.dumps(
            {
                "video_path": os.path.abspath(video_path),
                "poster_path": os.path.abspath(poster_path),
                "fps": fps,
                "frame_count": frame_count,
                "width": int(width),
                "height": int(height),
                "draft_id": draft_id,
                "filename": video_file,
                "subfolder": _subfolder,
                "poster_filename": os.path.basename(poster_path),
            }
        ).encode("utf-8")
        PromptServer.instance.send_sync(MOOSHIE_VIDEO_EVENT_TYPE, payload)
        return {"ui": {"images": []}}

    @classmethod
    def IS_CHANGED(cls, video, filename_prefix="mooshie_video", metadata_json="", draft_id=""):
        # Always re-execute — output nodes should never be cached. Without this,
        # a regenerate with identical inputs (e.g. a pinned seed) cache-hits the
        # whole upstream chain: save_video() never runs, no new file or event is
        # produced, and the UI is left showing the previous video.
        return float("nan")


_MODEL_EXTENSIONS = (".safetensors", ".sft", ".ckpt", ".pt", ".pth", ".bin")


def _validate_model_path(node_name, path):
    """Resolve and sanity-check an absolute model path supplied as a STRING input.

    The stock loaders take a combo of filenames from one folder, so a model that
    physically sits in the "wrong" folder (a unet in models/checkpoints/, say) is
    rejected at /prompt validation time. MooshieUI detects the real model kind and
    passes an absolute path instead; the Tauri backend has already resolved it
    against ComfyUI's model roots, so here we only guard against typos and
    non-model files.
    """
    if not path or not path.strip():
        raise ValueError(f"{node_name}: empty model path")
    resolved = os.path.abspath(os.path.expanduser(path.strip()))
    if not os.path.isfile(resolved):
        raise ValueError(f"{node_name}: model file not found: {resolved}")
    if not resolved.lower().endswith(_MODEL_EXTENSIONS):
        raise ValueError(f"{node_name}: not a recognized model file: {resolved}")
    return resolved


class MooshieCheckpointLoaderPath:
    """CheckpointLoaderSimple that takes an absolute path instead of a folder combo."""

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "ckpt_path": ("STRING", {"default": "", "multiline": False}),
            }
        }

    RETURN_TYPES = ("MODEL", "CLIP", "VAE")
    FUNCTION = "load_checkpoint"
    CATEGORY = "mooshie"
    DESCRIPTION = (
        "Loads a full checkpoint (baked CLIP + VAE) from an absolute path, so a "
        "checkpoint stored outside models/checkpoints/ still loads."
    )

    def load_checkpoint(self, ckpt_path):
        path = _validate_model_path("MooshieCheckpointLoaderPath", ckpt_path)
        print(f"[MooshieCheckpointLoaderPath] loading {path}")
        out = comfy.sd.load_checkpoint_guess_config(
            path,
            output_vae=True,
            output_clip=True,
            embedding_directory=folder_paths.get_folder_paths("embeddings"),
        )
        return out[:3]


class MooshieDiffusionLoaderPath:
    """UNETLoader that takes an absolute path instead of a folder combo."""

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "unet_path": ("STRING", {"default": "", "multiline": False}),
            },
            "optional": {
                "weight_dtype": (
                    ["default", "fp8_e4m3fn", "fp8_e4m3fn_fast", "fp8_e5m2"],
                    {"default": "default"},
                ),
            },
        }

    RETURN_TYPES = ("MODEL",)
    FUNCTION = "load_unet"
    CATEGORY = "mooshie"
    DESCRIPTION = (
        "Loads a diffusion model (unet/DiT only, no baked CLIP or VAE) from an "
        "absolute path, so a split-file model stored outside "
        "models/diffusion_models/ still loads."
    )

    def load_unet(self, unet_path, weight_dtype="default"):
        if weight_dtype.startswith("fp8") and comfy.model_management.get_torch_device().type == "mps":
            raise ValueError("Explicit FP8 precision is not supported on Apple Metal. Use default precision.")
        path = _validate_model_path("MooshieDiffusionLoaderPath", unet_path)
        # Mirrors core UNETLoader's dtype handling.
        model_options = {}
        if weight_dtype == "fp8_e4m3fn":
            model_options["dtype"] = torch.float8_e4m3fn
        elif weight_dtype == "fp8_e4m3fn_fast":
            model_options["dtype"] = torch.float8_e4m3fn
            model_options["fp8_optimizations"] = True
        elif weight_dtype == "fp8_e5m2":
            model_options["dtype"] = torch.float8_e5m2

        print(f"[MooshieDiffusionLoaderPath] loading {path} (weight_dtype={weight_dtype})")
        model = comfy.sd.load_diffusion_model(path, model_options=model_options)
        return (model,)


class MooshieLoadVideoPath:
    """Decode an mp4 from an absolute path into frames plus audio.

    ComfyUI's stock loaders read a filename inside the input directory, but the
    gallery lives elsewhere and post-hoc interpolation has to re-open a clip
    that was already saved. The Rust side proves the path sits inside the
    caller's own gallery before it ever reaches here.

    `output_fps` is returned rather than assumed so the caller never has to
    guess the source rate: interpolating an already-interpolated 48 fps clip
    yields 96, not 48.
    """

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "video_path": ("STRING", {"default": "", "multiline": False}),
                "fps_multiplier": ("INT", {"default": 2, "min": 1, "max": 8}),
            }
        }

    RETURN_TYPES = ("IMAGE", "AUDIO", "FLOAT")
    RETURN_NAMES = ("images", "audio", "output_fps")
    FUNCTION = "load_video"
    CATEGORY = "mooshie"
    DESCRIPTION = (
        "Loads an mp4 from an absolute path as frames plus audio, and reports "
        "the playback rate the interpolated result should use."
    )

    def load_video(self, video_path, fps_multiplier=2):
        # Imported lazily so a ComfyUI install without PyAV can still load the
        # rest of this module.
        import av

        path = (video_path or "").strip()
        if not path:
            raise ValueError("MooshieLoadVideoPath: empty video path")
        resolved = os.path.abspath(os.path.expanduser(path))
        if not os.path.isfile(resolved):
            raise ValueError(f"MooshieLoadVideoPath: file not found: {resolved}")

        frames = []
        source_fps = 24.0
        with av.open(resolved) as container:
            if not container.streams.video:
                raise ValueError(f"MooshieLoadVideoPath: no video stream in {resolved}")
            stream = container.streams.video[0]
            stream.thread_type = "AUTO"
            if stream.average_rate:
                source_fps = float(stream.average_rate)
            for frame in container.decode(stream):
                frames.append(frame.to_ndarray(format="rgb24"))

        if not frames:
            raise ValueError(f"MooshieLoadVideoPath: decoded zero frames from {resolved}")

        images = torch.from_numpy(np.stack(frames).astype(np.float32) / 255.0)
        audio = self._load_audio(resolved, len(frames) / source_fps)
        print(
            f"[MooshieLoadVideoPath] {len(frames)} frames at {source_fps:.3f} fps "
            f"from {resolved}"
        )
        return (images, audio, float(source_fps * fps_multiplier))

    @staticmethod
    def _load_audio(path, duration_seconds):
        """Decode the audio track, or synthesise silence of the same length.

        Returning silence rather than None lets the graph wire `audio`
        unconditionally: CreateVideo accepts a silent track, but a missing
        required link fails prompt validation outright.
        """
        import av

        sample_rate = 44100
        chunks = []
        try:
            with av.open(path) as container:
                if container.streams.audio:
                    stream = container.streams.audio[0]
                    sample_rate = int(stream.rate or sample_rate)
                    resampler = av.audio.resampler.AudioResampler(
                        format="fltp", layout="stereo", rate=sample_rate
                    )
                    for frame in container.decode(stream):
                        for resampled in resampler.resample(frame):
                            chunks.append(resampled.to_ndarray())
                    for resampled in resampler.resample(None):
                        chunks.append(resampled.to_ndarray())
        except Exception as exc:
            # A broken audio track must not lose the user's interpolated video.
            print(f"[MooshieLoadVideoPath] audio decode failed ({exc}), using silence")
            chunks = []

        if chunks:
            waveform = torch.from_numpy(np.concatenate(chunks, axis=1)).unsqueeze(0)
        else:
            samples = max(1, int(round(duration_seconds * sample_rate)))
            waveform = torch.zeros((1, 2, samples), dtype=torch.float32)
        return {"waveform": waveform, "sample_rate": sample_rate}

    @classmethod
    def IS_CHANGED(cls, video_path, fps_multiplier=2):
        # Re-run when the file on disk changes, not just when the path string
        # does, so re-interpolating an overwritten clip is not served stale.
        try:
            return os.path.getmtime(os.path.abspath(os.path.expanduser((video_path or "").strip())))
        except OSError:
            return float("nan")


class MooshieLoadReferenceVideo:
    """Decode a reference video from ComfyUI's input directory at 24 fps for MiniMax H3 ref2va."""

    MAX_SHORT_EDGE = 768
    MAX_PIXELS = 768 * 1344
    AUDIO_SR = 44100

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "video": ("STRING", {"default": "", "multiline": False}),
            },
            "optional": {
                "include_audio": ("BOOLEAN", {"default": True}),
                "max_seconds": ("FLOAT", {"default": 15.0, "min": 0.5, "max": 15.0, "step": 0.5}),
                "fps": ("FLOAT", {"default": 24.0, "min": 1.0, "max": 60.0, "step": 1.0}),
            },
        }

    RETURN_TYPES = ("IMAGE", "AUDIO")
    RETURN_NAMES = ("images", "audio")
    FUNCTION = "load_video"
    CATEGORY = "mooshie"
    DESCRIPTION = (
        "Loads an uploaded reference video from ComfyUI's input directory, resampled to 24 fps "
        "with optional audio for MiniMax H3 reference-to-video."
    )

    @classmethod
    def _resolve_input_video(cls, video):
        raw = (video or "").strip()
        if not raw:
            raise ValueError("MooshieLoadReferenceVideo: empty video filename")
        name, _ = folder_paths.annotated_filepath(raw)
        input_dir = os.path.realpath(folder_paths.get_input_directory())
        candidate = os.path.realpath(os.path.join(input_dir, name))
        if os.path.commonpath((input_dir, candidate)) != input_dir or candidate == input_dir:
            raise ValueError(f"MooshieLoadReferenceVideo: invalid input video path: {raw!r}")
        if not os.path.isfile(candidate):
            raise ValueError(f"MooshieLoadReferenceVideo: file not found: {candidate}")
        return candidate

    @classmethod
    def _decode_target_size(cls, width, height):
        import math

        scale = min(1.0, cls.MAX_SHORT_EDGE / max(1, min(width, height)))
        if width * height * scale * scale > cls.MAX_PIXELS:
            scale = math.sqrt(cls.MAX_PIXELS / float(width * height))
        dst_w = max(16, int(round(width * scale)) // 2 * 2)
        dst_h = max(16, int(round(height * scale)) // 2 * 2)
        return dst_w, dst_h

    @classmethod
    def _load_audio(cls, path, max_duration_seconds):
        import av

        chunks = []
        try:
            with av.open(path) as container:
                if not container.streams.audio:
                    return None
                stream = container.streams.audio[0]
                resampler = av.audio.resampler.AudioResampler(
                    format="fltp", layout="stereo", rate=cls.AUDIO_SR
                )
                max_samples = max(1, int(round(max_duration_seconds * cls.AUDIO_SR)))
                collected = 0
                for frame in container.decode(stream):
                    for resampled in resampler.resample(frame):
                        arr = resampled.to_ndarray()
                        chunks.append(arr)
                        collected += arr.shape[1]
                    if collected >= max_samples:
                        break
                if collected < max_samples:
                    for resampled in resampler.resample(None):
                        arr = resampled.to_ndarray()
                        chunks.append(arr)
                        collected += arr.shape[1]
        except Exception as exc:
            print(f"[MooshieLoadReferenceVideo] audio decode skipped ({exc})")
            return None

        if not chunks:
            return None
        waveform_np = np.concatenate(chunks, axis=1)
        max_samples = max(1, int(round(max_duration_seconds * cls.AUDIO_SR)))
        waveform_np = waveform_np[:, :max_samples]
        if waveform_np.shape[1] <= 0:
            return None
        waveform = torch.from_numpy(waveform_np).unsqueeze(0)
        return {"waveform": waveform, "sample_rate": cls.AUDIO_SR}

    def load_video(self, video, include_audio=True, max_seconds=15.0, fps=24.0):
        import av

        candidate = self._resolve_input_video(video)
        target_fps = max(1.0, float(fps))
        max_dur = max(0.5, min(15.0, float(max_seconds)))
        max_out_frames = max(5, int(round(max_dur * target_fps)))
        stop_after = max_dur + (1.0 / target_fps)

        frames = []
        first_time = None
        prev = None
        decoded_count = 0
        dst_w = dst_h = 0

        with av.open(candidate) as container:
            if not container.streams.video:
                raise ValueError(f"MooshieLoadReferenceVideo: no video stream in {candidate}")
            stream = container.streams.video[0]
            stream.thread_type = "AUTO"
            src_w = stream.width or stream.codec_context.width
            src_h = stream.height or stream.codec_context.height
            if not src_w or not src_h:
                raise ValueError(f"MooshieLoadReferenceVideo: invalid dimensions in {candidate}")
            dst_w, dst_h = self._decode_target_size(src_w, src_h)
            fallback_fps = float(stream.average_rate) if stream.average_rate else target_fps

            for frame in container.decode(stream):
                ftime = frame.time
                if ftime is None and frame.pts is not None and stream.time_base:
                    ftime = float(frame.pts * stream.time_base)
                if ftime is None:
                    ftime = decoded_count / max(1.0, fallback_fps)
                decoded_count += 1

                if first_time is None:
                    first_time = ftime
                rel_t = max(0.0, ftime - first_time)
                if rel_t > stop_after and len(frames) >= 5:
                    break

                rgb = frame.reformat(width=dst_w, height=dst_h, format="rgb24").to_ndarray()
                while len(frames) < max_out_frames:
                    target_t = len(frames) / target_fps
                    if rel_t < target_t - 1e-6:
                        break
                    if prev is not None and abs(prev[0] - target_t) < abs(rel_t - target_t):
                        frames.append(prev[1])
                    else:
                        frames.append(rgb)
                prev = (rel_t, rgb)
                if len(frames) >= max_out_frames:
                    break

        if len(frames) < 5:
            raise ValueError(
                "MooshieLoadReferenceVideo: reference video needs at least 5 frames (~0.2s at 24 fps)"
            )

        images = torch.from_numpy(np.asarray(frames, dtype=np.float32) / 255.0)
        actual_duration = len(frames) / target_fps
        audio = self._load_audio(candidate, actual_duration) if include_audio else None
        print(
            f"[MooshieLoadReferenceVideo] {len(frames)} frames ({dst_w}x{dst_h} @ {target_fps:.1f} fps, "
            f"audio={'yes' if audio is not None else 'no'}) from {candidate}"
        )
        return (images, audio)

    @classmethod
    def IS_CHANGED(cls, video, include_audio=True, max_seconds=15.0, fps=24.0):
        try:
            candidate = cls._resolve_input_video(video)
            return (os.path.getmtime(candidate), bool(include_audio), float(max_seconds), float(fps))
        except Exception:
            return float("nan")


class MooshieFaceDetect:
    """Detect faces and report the boxes as JSON. No sampling, no model load.

    The NovelAI face detailer keeps detection local but sends each crop to
    NovelAI, so the crop, the repaint and the composite all happen in Rust.
    All ComfyUI is asked for here is where the faces are, which is why this
    node loads neither a checkpoint nor a VAE.

    The result reaches Rust through the history endpoint as
    `outputs[<node>]["text"][0]`, a JSON object of the form
    `{"width": W, "height": H, "boxes": [{"x1": .., "y1": .., "x2": .., "y2":
    .., "confidence": ..}, ...]}` with boxes sorted most-confident first.
    """

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "image": ("IMAGE",),
                "detector_model": (folder_paths.get_filename_list("ultralytics"),),
                "bbox_threshold": ("FLOAT", {"default": 0.5, "min": 0.0, "max": 1.0, "step": 0.05}),
                "max_faces": ("INT", {"default": 0, "min": 0, "max": 100}),
            },
            "optional": {
                "include_masks": ("BOOLEAN", {"default": False}),
            },
        }

    RETURN_TYPES = ()
    FUNCTION = "detect"
    CATEGORY = "mooshie"
    OUTPUT_NODE = True

    def detect(self, image, detector_model, bbox_threshold, max_faces=0, include_masks=False):
        from ultralytics import YOLO

        B, H, W, C = image.shape
        payload = {"width": int(W), "height": int(H), "boxes": []}

        model_path = folder_paths.get_full_path("ultralytics", detector_model)
        if model_path is None:
            print(f"[MooshieFaceDetect] Model not found: {detector_model}")
            payload["error"] = f"detector model not found: {detector_model}"
            return {"ui": {"text": [json.dumps(payload)]}}

        yolo = YOLO(model_path)
        try:
            # Only the first frame is inspected: the caller runs one image at a
            # time, and a batch would have no way to say which boxes belong to
            # which frame in a single flat list.
            frame = image[0].cpu().numpy()
            if np.isnan(frame).any():
                print("[MooshieFaceDetect] WARNING: NaN values in input image, replacing with zeros")
                frame = np.nan_to_num(frame, nan=0.0)
            img_np = (frame * 255).astype(np.uint8)

            detections = yolo(img_np, verbose=False)
            if detections and len(detections[0].boxes) > 0:
                raw_boxes = detections[0].boxes
                # Sorted by index rather than box object so kept detections stay
                # paired with their segmentation masks.
                order = [
                    i
                    for i in range(len(raw_boxes))
                    if raw_boxes[i].conf[0].item() >= bbox_threshold
                ]
                order = sorted(
                    order,
                    key=lambda i: raw_boxes[i].conf[0].item(),
                    reverse=True,
                )
                if max_faces > 0:
                    order = order[:max_faces]
                seg_masks = (
                    detections[0].masks.data
                    if (include_masks and detections[0].masks is not None)
                    else None
                )
                for i in order:
                    box = raw_boxes[i]
                    x1, y1, x2, y2 = box.xyxy[0].cpu().int().tolist()
                    entry = {
                        "x1": int(x1),
                        "y1": int(y1),
                        "x2": int(x2),
                        "y2": int(y2),
                        "confidence": float(box.conf[0].item()),
                    }
                    if seg_masks is not None:
                        try:
                            import base64
                            from PIL import Image as PILImage

                            m = torch.nn.functional.interpolate(
                                seg_masks[i][None, None].float().cpu(),
                                size=(int(H), int(W)),
                                mode="bilinear",
                                align_corners=False,
                            )[0, 0]
                            cx1 = max(0, int(x1))
                            cy1 = max(0, int(y1))
                            cx2 = min(int(W), int(x2))
                            cy2 = min(int(H), int(y2))
                            if cx2 > cx1 and cy2 > cy1:
                                crop = (
                                    (m[cy1:cy2, cx1:cx2].clamp(0.0, 1.0) * 255.0)
                                    .to(torch.uint8)
                                    .numpy()
                                )
                                buf = io.BytesIO()
                                PILImage.fromarray(crop, mode="L").save(buf, format="PNG")
                                entry["mask_png"] = base64.b64encode(buf.getvalue()).decode("ascii")
                        except Exception as exc:
                            print(f"[MooshieFaceDetect] Mask encode failed: {exc}")
                    payload["boxes"].append(entry)
        finally:
            del yolo

        return {"ui": {"text": [json.dumps(payload)]}}


class MooshieSigmaTail:
    """Schedule for the remaining steps of a paused run.

    A paused run stopped at `sigmas[at_step]` of its original schedule. This
    returns `steps + 1` sigmas that start exactly there and end at zero,
    spaced the way `scheduler` would space them, so the resumed stage can use
    a different scheduler or a different number of remaining steps without
    the noise level it starts from being wrong.
    """

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "model": ("MODEL",),
                "sigmas": ("SIGMAS",),
                "at_step": ("INT", {"default": 0, "min": 0, "max": 10000}),
                "scheduler": (comfy.samplers.KSampler.SCHEDULERS,),
                "steps": ("INT", {"default": 10, "min": 1, "max": 10000}),
            }
        }

    RETURN_TYPES = ("SIGMAS",)
    FUNCTION = "build"
    CATEGORY = "mooshie/pause"

    def build(self, model, sigmas, at_step, scheduler, steps):
        sigmas = sigmas.detach().float().cpu()
        at_step = max(0, min(int(at_step), sigmas.shape[0] - 1))
        sigma_start = sigmas[at_step].item()
        if sigma_start <= 0.0:
            print("[MooshieSigmaTail] paused schedule is already at zero; nothing left to sample")
            return (torch.zeros(2),)

        # A fine schedule under the requested scheduler, cut where it first
        # falls to the paused noise level, then resampled to the requested
        # step count. Works for every scheduler ComfyUI knows, including
        # timestep-spaced ones (normal, simple, sgm_uniform) that have no
        # closed form between two arbitrary sigmas.
        model_sampling = model.get_model_object("model_sampling")
        fine = comfy.samplers.calculate_sigmas(model_sampling, scheduler, 1000).float().cpu()
        below = (fine <= sigma_start).nonzero()
        first = int(below[0].item()) if below.numel() > 0 else fine.shape[0] - 1
        tail = fine[first:]
        if tail.shape[0] < 2:
            tail = torch.tensor([sigma_start, 0.0])

        positions = torch.linspace(0.0, float(tail.shape[0] - 1), int(steps) + 1)
        lower = positions.floor().long().clamp(0, tail.shape[0] - 1)
        upper = (lower + 1).clamp(0, tail.shape[0] - 1)
        frac = positions - lower.float()
        out = tail[lower] * (1.0 - frac) + tail[upper] * frac
        out[0] = sigma_start
        out[-1] = 0.0
        return (out,)


class MooshieResumeEdit:
    """Paint a correction into a paused latent at the paused noise level.

    `edited_latent` is the VAE encoding of the paused preview with the user's
    changes painted on it. It is noised to `sigmas[at_step]` with the model's
    own noise schedule, then blended into `paused_latent` where `mask` is
    white. The resumed sampler carries on from the blend as if the edit had
    been there from the start. Without a mask the whole latent is replaced.
    """

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "model": ("MODEL",),
                "sigmas": ("SIGMAS",),
                "at_step": ("INT", {"default": 0, "min": 0, "max": 10000}),
                "edited_latent": ("LATENT",),
                "paused_latent": ("LATENT",),
                "seed": ("INT", {"default": 0, "min": 0, "max": 0xFFFFFFFFFFFFFFFF}),
            },
            "optional": {
                "mask": ("MASK",),
            },
        }

    RETURN_TYPES = ("LATENT",)
    FUNCTION = "blend"
    CATEGORY = "mooshie/pause"

    def blend(self, model, sigmas, at_step, edited_latent, paused_latent, seed, mask=None):
        sigmas = sigmas.detach().float().cpu()
        at_step = max(0, min(int(at_step), sigmas.shape[0] - 1))
        sigma = sigmas[at_step]

        model_sampling = model.get_model_object("model_sampling")
        process_in = model.model.process_latent_in
        process_out = model.model.process_latent_out

        edited = edited_latent["samples"].detach().float().cpu()
        paused = paused_latent["samples"].detach().float().cpu()
        if edited.ndim == 4 and edited.shape[-2:] != paused.shape[-2:]:
            print(
                "[MooshieResumeEdit] edited latent %s does not match paused latent %s; resizing"
                % (tuple(edited.shape), tuple(paused.shape))
            )
            edited = torch.nn.functional.interpolate(
                edited, size=paused.shape[-2:], mode="bilinear"
            )
        if edited.shape[0] != paused.shape[0]:
            edited = edited[:1].expand(paused.shape[0], *edited.shape[1:]).contiguous()

        # Noise the edit the same way the sampler noised the first stage, in
        # the model's latent space, so eps, v-prediction and flow-matching
        # models all land at the paused noise level.
        z_edit = process_in(edited)
        z_paused = process_in(paused)
        noise = comfy.sample.prepare_noise(z_edit, seed).float().cpu()
        z_noisy = model_sampling.noise_scaling(sigma.reshape([1] * z_edit.ndim), noise, z_edit)
        # Sampler outputs undo their ending noise scale before returning a
        # LATENT. Match that representation: resume applies the start scale
        # again even with add_noise disabled. Flow models would otherwise
        # multiply the edited region by (1 - sigma) a second time.
        z_noisy = model_sampling.inverse_noise_scaling(sigma, z_noisy)

        if mask is None:
            blended = z_noisy
        else:
            m = mask.detach().float().cpu()
            m = m.reshape((-1, 1) + tuple(m.shape[-2:]))
            m = torch.nn.functional.interpolate(m, size=z_paused.shape[-2:], mode="bilinear")
            if m.shape[0] != z_paused.shape[0]:
                m = m[:1].expand(z_paused.shape[0], *m.shape[1:])
            if z_paused.ndim == 5:
                m = m.unsqueeze(2)
            blended = z_noisy * m + z_paused * (1.0 - m)

        out = paused_latent.copy()
        out["samples"] = process_out(blended)
        out.pop("noise_mask", None)
        return (out,)


class MooshieYuE2Plan:
    """Native YuE2 planning with an explicit end-token/budget receipt."""

    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "clip": ("CLIP",), "style": ("STRING", {"multiline": True}),
            "lyrics": ("STRING", {"multiline": True}),
            "seed": ("INT", {"default": 0, "min": 0, "max": 0xffffffffffffffff}),
            "mode": (["full", "melody"],),
            "max_abc_tokens": ("INT", {"default": 8192, "min": 1, "max": 20000}),
        }}

    RETURN_TYPES = ("STRING", "STRING")
    RETURN_NAMES = ("abc", "receipt")
    FUNCTION = "plan"
    CATEGORY = "mooshie/music"

    def plan(self, clip, style, lyrics, seed, mode, max_abc_tokens):
        tokens = clip.tokenize(style, lyrics=lyrics, cot=mode, seed=seed, max_tokens=max_abc_tokens)
        ids = clip.generate(tokens, max_length=max_abc_tokens, temperature=0.7,
                            top_p=0.9, top_k=30, repetition_penalty=1.005, seed=seed)
        # The supported native generator omits ABC_END from returned ids and
        # returns immediately on it. Exactly max_length ids therefore means
        # that every iteration produced a non-end token, including the last.
        # This is the token stopping contract, not an estimate from score/audio length.
        if not isinstance(ids, list) or len(ids) > max_abc_tokens:
            raise RuntimeError("Unsupported YuE2 planner token result; update the music adapter.")
        receipt = {"adapter": "mooshie-yue2-1", "abc_truncated": len(ids) == max_abc_tokens,
                   "abc_tokens": len(ids), "max_abc_tokens": max_abc_tokens}
        return clip.decode(ids), json.dumps(receipt)


class MooshieYuE2Music:
    """Native semantic generation with guidance and a small, serializable receipt."""

    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "clip": ("CLIP",), "style": ("STRING", {"multiline": True}),
            "lyrics": ("STRING", {"multiline": True}), "abc": ("STRING", {"multiline": True}),
            "seed": ("INT", {"default": 0, "min": 0, "max": 0xffffffffffffffff}),
            "mode": (["full", "melody"],),
            "max_duration": ("FLOAT", {"default": 120.0, "min": 1.0, "max": 360.0}),
            "temperature": ("FLOAT", {"default": 1.0, "min": 0.0, "max": 5.0}),
            "top_p": ("FLOAT", {"default": 0.95, "min": 0.01, "max": 1.0}),
            "top_k": ("INT", {"default": 100, "min": 1, "max": 32768}),
            "repetition_penalty": ("FLOAT", {"default": 1.2, "min": 0.01, "max": 10.0}),
            "cfg_scale": ("FLOAT", {"default": -1.0, "min": -1.0, "max": 20.0}),
        }}

    RETURN_TYPES = ("CONDITIONING", "FLOAT", "STRING")
    RETURN_NAMES = ("conditioning", "seconds", "receipt")
    FUNCTION = "generate"
    CATEGORY = "mooshie/music"

    def generate(self, clip, style, lyrics, abc, seed, mode, max_duration,
                 temperature, top_p, top_k, repetition_penalty, cfg_scale):
        from comfy.text_encoders.yue2 import FRAMES_PER_SECOND
        if not abc.strip():
            mode = "off"
        if cfg_scale == -1:
            cfg_scale = 1.01 if mode == "off" else 1.0
        if not 0 <= cfg_scale <= 20:
            raise ValueError("Semantic guidance must be automatic (-1), or 0–20.")
        tokens = clip.tokenize(style, lyrics=lyrics, cot=mode, abc=abc, seed=seed,
                               max_tokens=max(1, round(max_duration * FRAMES_PER_SECOND)),
                               temperature=temperature, top_p=top_p, top_k=top_k,
                               repetition_penalty=repetition_penalty, cfg_scale=cfg_scale)
        conditioning = clip.encode_from_tokens_scheduled(tokens)
        metadata = conditioning[0][1]
        seconds = metadata["yue2_frames"] / FRAMES_PER_SECOND
        truncated = metadata.get("yue2_truncated")
        receipt = {"adapter": "mooshie-yue2-1", "semantic_truncated": truncated if isinstance(truncated, bool) else None,
                   "semantic_frames": metadata["yue2_frames"], "generated_seconds": seconds,
                   "cfg_scale": cfg_scale, "mode": mode}
        return conditioning, seconds, json.dumps(receipt)


class MooshieMusicLoadAudio:
    """Load an app-owned music recording and enforce temporary upload bounds."""

    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {"audio": ("STRING",)}}

    RETURN_TYPES = ("AUDIO",)
    FUNCTION = "load"
    CATEGORY = "mooshie/music"

    @classmethod
    def IS_CHANGED(cls, audio):
        return float("nan")

    def load(self, audio):
        import av
        from comfy.model_management import throw_exception_if_processing_interrupted
        from pathlib import Path
        import time
        cover_pattern = r"mooshie_cover_[0-9a-f-]{36}\.(wav|mp3|flac|m4a|ogg|opus|aiff|aif)"
        music_pattern = r"mooshie_music_[0-9a-f-]{36}\.(wav|mp3|flac|m4a|ogg|opus|aiff|aif)"
        is_cover = bool(re.fullmatch(cover_pattern, audio))
        is_music = bool(re.fullmatch(music_pattern, audio))
        if not is_cover and not is_music:
            raise ValueError("Invalid temporary music recording name.")
        root = Path(folder_paths.get_input_directory()).resolve()
        source = root / audio
        if source.is_symlink() or source.resolve().parent != root:
            raise ValueError("Music recording must be a regular file in the input folder.")
        # Cancelled queues or reusable music inputs can leave temporary uploads behind.
        # Only these namespaced, bounded-lifetime files are eligible for cleanup.
        for glob_pattern, rx in (("mooshie_cover_*", cover_pattern), ("mooshie_music_*", music_pattern)):
            for old in root.glob(glob_pattern):
                try:
                    if re.fullmatch(rx, old.name) and not old.is_symlink() and time.time() - old.stat().st_mtime > 86400:
                        old.unlink()
                except OSError:
                    pass
        try:
            max_bytes = 64 * 1024 * 1024 if is_cover else 128 * 1024 * 1024
            if not source.is_file() or source.stat().st_size > max_bytes:
                raise ValueError("Missing music recording or source exceeds size limit.")
            # Decode incrementally with a hard duration bound. Container metadata
            # can be absent or wrong; never accumulate hours from a small MP3.
            sample_rate = 44100 if is_cover else 48000
            max_seconds = 360 if is_cover else 1000
            frames, samples = [], 0
            with av.open(str(source)) as container:
                if not container.streams.audio:
                    raise ValueError("The recording has no audio stream.")
                stream = container.streams.audio[0]
                resampler = av.AudioResampler(format="fltp", layout="stereo", rate=sample_rate)
                def append(frame):
                    nonlocal samples
                    samples += frame.samples
                    if samples > max_seconds * sample_rate:
                        raise ValueError(f"Audio source exceeds {max_seconds} seconds. Trim it first.")
                    frames.append(torch.from_numpy(frame.to_ndarray()))
                for frame in container.decode(streams=stream.index):
                    throw_exception_if_processing_interrupted()
                    for output in resampler.resample(frame):
                        append(output)
                for output in resampler.resample(None):
                    append(output)
            if not frames:
                raise ValueError("No audio frames decoded.")
            waveform = torch.cat(frames, dim=1)
            return ({"waveform": waveform.unsqueeze(0), "sample_rate": sample_rate},)
        finally:
            if is_cover:
                try:
                    source.unlink(missing_ok=True)
                except OSError:
                    pass


class MooshieAudioLatentMask:
    """Attach a 3D [B, 1, T] noise_mask to an ACE-Step 1.5 audio latent for repaint."""

    AUDIO_FPS = 48000.0 / 1920.0

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "latent": ("LATENT",),
                "start_seconds": ("FLOAT", {"default": 0.0, "min": 0.0, "max": 1000.0, "step": 0.1}),
                "end_seconds": ("FLOAT", {"default": 10.0, "min": 0.0, "max": 1000.0, "step": 0.1}),
            }
        }

    RETURN_TYPES = ("LATENT",)
    FUNCTION = "mask"
    CATEGORY = "mooshie/music"

    def mask(self, latent, start_seconds, end_seconds):
        samples = latent.get("samples") if isinstance(latent, dict) else None
        if not torch.is_tensor(samples) or samples.ndim != 3:
            raise ValueError("MooshieAudioLatentMask requires a 3D [B, C, T] audio latent.")
        start_s = float(start_seconds)
        end_s = float(end_seconds)
        if start_s < 0.0 or end_s <= start_s:
            raise ValueError("MooshieAudioLatentMask: end_seconds must be greater than start_seconds.")
        batch_size, _, total_frames = samples.shape
        start_frame = max(0, int(round(start_s * self.AUDIO_FPS)))
        end_frame = min(total_frames, int(round(end_s * self.AUDIO_FPS)))
        if start_frame >= total_frames or end_frame <= start_frame:
            raise ValueError(
                f"MooshieAudioLatentMask: range {start_s:.2f}s-{end_s:.2f}s is outside audio duration ({total_frames / self.AUDIO_FPS:.2f}s)."
            )
        noise_mask = torch.zeros((batch_size, 1, total_frames), dtype=torch.float32, device=samples.device)
        noise_mask[:, :, start_frame:end_frame] = 1.0
        out = latent.copy()
        out["noise_mask"] = noise_mask
        return (out,)


class MooshieAudioLatentExtend:
    """Concatenate a 3D audio latent with an extension latent along time (dim=-1) and mask the tail."""

    @classmethod
    def INPUT_TYPES(cls):
        return {
            "required": {
                "source_latent": ("LATENT",),
                "extend_latent": ("LATENT",),
            }
        }

    RETURN_TYPES = ("LATENT",)
    FUNCTION = "extend"
    CATEGORY = "mooshie/music"

    def extend(self, source_latent, extend_latent):
        src = source_latent.get("samples") if isinstance(source_latent, dict) else None
        ext = extend_latent.get("samples") if isinstance(extend_latent, dict) else None
        if not torch.is_tensor(src) or src.ndim != 3 or not torch.is_tensor(ext) or ext.ndim != 3:
            raise ValueError("MooshieAudioLatentExtend requires 3D [B, C, T] audio latents.")
        ext = ext.to(device=src.device, dtype=src.dtype)
        if ext.shape[0] != src.shape[0]:
            ext = comfy.utils.repeat_to_batch_size(ext, src.shape[0])
        if ext.shape[1] < src.shape[1]:
            pad = torch.zeros(
                (ext.shape[0], src.shape[1] - ext.shape[1], ext.shape[2]),
                dtype=src.dtype,
                device=src.device,
            )
            ext = torch.cat((ext, pad), dim=1)
        elif ext.shape[1] > src.shape[1]:
            ext = ext[:, : src.shape[1], :]
        combined = torch.cat((src, ext), dim=-1)
        mask_src = torch.zeros((combined.shape[0], 1, src.shape[-1]), dtype=torch.float32, device=combined.device)
        mask_ext = torch.ones((combined.shape[0], 1, ext.shape[-1]), dtype=torch.float32, device=combined.device)
        out = source_latent.copy()
        out["samples"] = combined
        out["noise_mask"] = torch.cat((mask_src, mask_ext), dim=-1)
        return (out,)


NODE_CLASS_MAPPINGS = {
    "MooshieYuE2Plan": MooshieYuE2Plan,
    "MooshieYuE2Music": MooshieYuE2Music,
    "MooshieMusicLoadAudio": MooshieMusicLoadAudio,
    "MooshieAudioLatentMask": MooshieAudioLatentMask,
    "MooshieAudioLatentExtend": MooshieAudioLatentExtend,
    "MooshieSigmaTail": MooshieSigmaTail,
    "MooshieResumeEdit": MooshieResumeEdit,
    "MooshieFaceDetailer": MooshieFaceDetailer,
    "MooshieFaceDetect": MooshieFaceDetect,
    "MooshieSegmentDetailer": MooshieSegmentDetailer,
    "MooshieMaskDetailer": MooshieMaskDetailer,
    "MooshieSkinContrast": MooshieSkinContrast,
    "MooshieSaveImage": MooshieSaveImage,
    "MooshieCheckpointLoaderPath": MooshieCheckpointLoaderPath,
    "MooshieDiffusionLoaderPath": MooshieDiffusionLoaderPath,
    "MooshieSaveVideo": MooshieSaveVideo,
    "MooshieLoadVideoPath": MooshieLoadVideoPath,
    "MooshieLoadReferenceVideo": MooshieLoadReferenceVideo,
}

from .h3_drafts import NODE_CLASS_MAPPINGS as H3_DRAFT_NODES, register_routes as register_h3_draft_routes
NODE_CLASS_MAPPINGS.update(H3_DRAFT_NODES)
register_h3_draft_routes()

from .h3_preview import NODE_CLASS_MAPPINGS as H3_PREVIEW_NODES
NODE_CLASS_MAPPINGS.update(H3_PREVIEW_NODES)

# Anima art style reference (vendored, Apache-2.0, see anima_art_style.LICENSE).
from .anima_art_style import (
    NODE_CLASS_MAPPINGS as ANIMA_ART_STYLE_NODES,
    NODE_DISPLAY_NAME_MAPPINGS as ANIMA_ART_STYLE_NAMES,
)
NODE_CLASS_MAPPINGS.update(ANIMA_ART_STYLE_NODES)

from .gguf_compat import install as install_gguf_compat
install_gguf_compat()

from .int8_compat import install as install_int8_compat
install_int8_compat()

NODE_DISPLAY_NAME_MAPPINGS = {
    "MooshieH3LivePreview": "Mooshie H3 Live Preview (taeh3)",
    "MooshieYuE2Plan": "Mooshie YuE2 Score and Status",
    "MooshieYuE2Music": "Mooshie YuE2 Music and Status",
    "MooshieMusicLoadAudio": "Mooshie Temporary Cover Audio",
    "MooshieAudioLatentMask": "Mooshie Audio Latent Mask",
    "MooshieAudioLatentExtend": "Mooshie Audio Latent Extend",
    "MooshieSigmaTail": "Mooshie Sigma Tail (resume)",
    "MooshieResumeEdit": "Mooshie Resume Edit (paused latent)",
    "MooshieFaceDetailer": "Mooshie Face Detailer",
    "MooshieFaceDetect": "Mooshie Face Detect",
    "MooshieSegmentDetailer": "Mooshie Segment Detailer",
    "MooshieMaskDetailer": "Mooshie Mask Detailer",
    "MooshieSkinContrast": "Mooshie Skin Contrast",
    "MooshieSaveImage": "Mooshie Save Image",
    "MooshieCheckpointLoaderPath": "Mooshie Checkpoint Loader (path)",
    "MooshieDiffusionLoaderPath": "Mooshie Diffusion Model Loader (path)",
    "MooshieSaveVideo": "Mooshie Save Video",
    "MooshieLoadVideoPath": "Mooshie Load Video (Path)",
    "MooshieLoadReferenceVideo": "Mooshie Load Reference Video",
}
NODE_DISPLAY_NAME_MAPPINGS.update(ANIMA_ART_STYLE_NAMES)
