//! Alpha preservation helpers for local refine and face detail passes.
//!
//! ComfyUI's `LoadImage` outputs an RGB `IMAGE` tensor, and NovelAI's `img2img`
//! ignores image transparency while blending seams against dark values around
//! transparent regions. Bleeding opaque RGB outwards before processing and
//! re-attaching a smoothly scaled alpha mask afterward keeps crisp cutout
//! edges without dark fringing.

use std::collections::VecDeque;

use image::imageops::FilterType;
use image::{GrayImage, Luma, RgbaImage};

const OPAQUE_ALPHA_THRESHOLD: u8 = 250;
const BLEED_PASSES: usize = 16;

/// True when `img` contains genuinely transparent pixels (alpha < 250).
pub fn has_real_transparency(img: &RgbaImage) -> bool {
    img.pixels().any(|p| p.0[3] < OPAQUE_ALPHA_THRESHOLD)
}

/// Bleed RGB colours from opaque pixels into transparent pixels and flatten
/// the returned image to `alpha = 255`, returning `(opaque_rgb, orig_alpha)`.
///
/// Iterative 4-neighbor flood-fill prevents black fringes around transparent
/// borders when ComfyUI's `LoadImage` or NovelAI `img2img` samples near them.
pub fn bleed_rgb_into_transparent(img: &RgbaImage) -> (RgbaImage, Vec<u8>) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let len = w * h;
    let mut orig_alpha = Vec::with_capacity(len);
    let mut rgb = vec![[0u8; 3]; len];
    let mut filled = vec![false; len];

    let mut sum_r: u64 = 0;
    let mut sum_g: u64 = 0;
    let mut sum_b: u64 = 0;
    let mut opaque_count: u64 = 0;

    for (idx, px) in img.pixels().enumerate() {
        let [r, g, b, a] = px.0;
        orig_alpha.push(a);
        rgb[idx] = [r, g, b];
        if a >= OPAQUE_ALPHA_THRESHOLD {
            filled[idx] = true;
            sum_r += u64::from(r);
            sum_g += u64::from(g);
            sum_b += u64::from(b);
            opaque_count += 1;
        }
    }

    let fallback = if opaque_count > 0 {
        [
            (sum_r / opaque_count) as u8,
            (sum_g / opaque_count) as u8,
            (sum_b / opaque_count) as u8,
        ]
    } else {
        [128, 128, 128]
    };

    if opaque_count > 0 && opaque_count < len as u64 {
        let mut queue: VecDeque<usize> = VecDeque::new();
        for idx in 0..len {
            if !filled[idx] {
                let x = idx % w;
                let y = idx / w;
                let has_filled_neighbor = (x > 0 && filled[idx - 1])
                    || (x + 1 < w && filled[idx + 1])
                    || (y > 0 && filled[idx - w])
                    || (y + 1 < h && filled[idx + w]);
                if has_filled_neighbor {
                    queue.push_back(idx);
                }
            }
        }

        let mut next_queue: VecDeque<usize> = VecDeque::new();
        for _ in 0..BLEED_PASSES {
            if queue.is_empty() {
                break;
            }
            let mut batch: Vec<(usize, [u8; 3])> = Vec::with_capacity(queue.len());
            while let Some(idx) = queue.pop_front() {
                if filled[idx] {
                    continue;
                }
                let x = idx % w;
                let y = idx / w;
                let mut acc = [0u32; 3];
                let mut n = 0u32;
                let neighbors = [
                    (x > 0).then(|| idx - 1),
                    (x + 1 < w).then(|| idx + 1),
                    (y > 0).then(|| idx - w),
                    (y + 1 < h).then(|| idx + w),
                ];
                for nb in neighbors.into_iter().flatten() {
                    if filled[nb] {
                        acc[0] += u32::from(rgb[nb][0]);
                        acc[1] += u32::from(rgb[nb][1]);
                        acc[2] += u32::from(rgb[nb][2]);
                        n += 1;
                    }
                }
                if n > 0 {
                    batch.push((
                        idx,
                        [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8],
                    ));
                }
            }
            if batch.is_empty() {
                break;
            }
            for (idx, color) in batch {
                rgb[idx] = color;
                filled[idx] = true;
                let x = idx % w;
                let y = idx / w;
                for nb in [
                    (x > 0).then(|| idx - 1),
                    (x + 1 < w).then(|| idx + 1),
                    (y > 0).then(|| idx - w),
                    (y + 1 < h).then(|| idx + w),
                ]
                .into_iter()
                .flatten()
                {
                    if !filled[nb] {
                        next_queue.push_back(nb);
                    }
                }
            }
            std::mem::swap(&mut queue, &mut next_queue);
        }
    }

    let mut out = RgbaImage::new(img.width(), img.height());
    for (idx, px) in out.pixels_mut().enumerate() {
        let [r, g, b] = if filled[idx] { rgb[idx] } else { fallback };
        *px = image::Rgba([r, g, b, 255]);
    }

    (out, orig_alpha)
}

/// Resize `orig_alpha` (`orig_w` x `orig_h`) to `refined_rgb`'s size and attach
/// it back as the image's alpha channel.
pub fn reattach_scaled_alpha(
    refined_rgb: &RgbaImage,
    orig_alpha: &[u8],
    orig_w: u32,
    orig_h: u32,
) -> RgbaImage {
    let (dst_w, dst_h) = (refined_rgb.width(), refined_rgb.height());
    let mut out = refined_rgb.clone();
    if orig_w == 0 || orig_h == 0 || orig_alpha.len() != (orig_w as usize) * (orig_h as usize) {
        return out;
    }

    if dst_w == orig_w && dst_h == orig_h {
        for (idx, px) in out.pixels_mut().enumerate() {
            px.0[3] = orig_alpha[idx];
        }
        return out;
    }

    let mut gray = GrayImage::new(orig_w, orig_h);
    for (idx, px) in gray.pixels_mut().enumerate() {
        *px = Luma([orig_alpha[idx]]);
    }
    let scaled = image::imageops::resize(&gray, dst_w, dst_h, FilterType::Triangle);
    for (px, alpha_px) in out.pixels_mut().zip(scaled.pixels()) {
        px.0[3] = alpha_px.0[0];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_image_reports_no_real_transparency() {
        let opaque = RgbaImage::from_pixel(16, 16, image::Rgba([120, 80, 40, 255]));
        assert!(!has_real_transparency(&opaque));

        let mut transparent = opaque.clone();
        transparent.put_pixel(4, 4, image::Rgba([0, 0, 0, 0]));
        assert!(has_real_transparency(&transparent));
    }

    #[test]
    fn bleed_rgb_extends_fg_color_instead_of_black_fringe() {
        let mut img = RgbaImage::from_pixel(10, 10, image::Rgba([0, 0, 0, 0]));
        for y in 3..7 {
            for x in 3..7 {
                img.put_pixel(x, y, image::Rgba([220, 140, 100, 255]));
            }
        }
        let (bled, alpha) = bleed_rgb_into_transparent(&img);
        assert_eq!(alpha.len(), 100);
        assert_eq!(alpha[0], 0);
        assert_eq!(alpha[4 * 10 + 4], 255);
        // Adjacent transparent pixel picks up subject color rather than [0, 0, 0].
        assert_eq!(bled.get_pixel(2, 4).0, [220, 140, 100, 255]);
        // Distant transparent pixel still gets bled or fallback color, never uninitialized.
        assert_eq!(bled.get_pixel(0, 0).0[3], 255);
        assert!(bled.get_pixel(0, 0).0[0] > 100);
    }

    #[test]
    fn reattach_scaled_alpha_preserves_cutout_at_upscaled_resolution() {
        let mut src = RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 0]));
        for y in 2..6 {
            for x in 2..6 {
                src.put_pixel(x, y, image::Rgba([200, 100, 50, 255]));
            }
        }
        let (_, orig_alpha) = bleed_rgb_into_transparent(&src);
        let refined = RgbaImage::from_pixel(16, 16, image::Rgba([200, 100, 50, 255]));
        let combined = reattach_scaled_alpha(&refined, &orig_alpha, 8, 8);
        assert_eq!(combined.get_pixel(0, 0).0[3], 0);
        assert_eq!(combined.get_pixel(8, 8).0[3], 255);
    }
}
