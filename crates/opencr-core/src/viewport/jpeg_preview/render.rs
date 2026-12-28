//! Worker-side rasterization. Clipping and Levels both need every visible tone.
use image::{Rgba, RgbaImage};

use super::{
    Request,
    mips::Mips,
    tones::{Tones, preview_size},
};
use crate::engine::{
    histogram::{jpeg_gray, luma_bin},
    levels::Levels,
};

const STRIPE_SPACING: u32 = 12;

// GPUI RenderImage stores BGRA bytes, including for image::RgbaImage buffers.
pub(super) fn warning(gray: u8, clipping: bool) -> Option<[u8; 4]> {
    match (clipping, gray) {
        (true, 0) => Some([255, 0, 0, 255]),
        (true, 255) => Some([0, 0, 255, 255]),
        _ => None,
    }
}

impl Request {
    pub(super) fn render(
        self,
        bgra: &[u8],
        [width, height]: [u32; 2],
        cache: &mut Option<Tones>,
        mips: &Mips,
    ) -> RgbaImage {
        let adjusted = self.levels != Levels::default();
        let [w, h] = preview_size(self.extent, self.needs_tones());
        let mut pixels = RgbaImage::new(w, h);
        if self.needs_tones() {
            let tones = cache.get_or_insert_with(|| {
                Tones::sample(bgra, [width, height], self.camera, self.extent, [w, h], self.grayscale)
            });
            let table = Tones::table(self.levels);
            for (i, (tone, pixel)) in tones.iter().zip(pixels.chunks_exact_mut(4)).enumerate() {
                let Some(gray) = tone.map(|index| table[index]) else {
                    continue;
                };
                if let Some(color) = warning(gray, self.clipping) {
                    pixel.copy_from_slice(&color);
                } else if self.zones.bits() != 0
                    && (i as u32 % w + i as u32 / w).is_multiple_of(STRIPE_SPACING)
                    && self.zones.contains_bin(gray as usize)
                {
                    let dim = gray / 6;
                    pixel.copy_from_slice(&[dim, dim, 213 + dim, 255]);
                } else if adjusted {
                    pixel.copy_from_slice(&[gray, gray, gray, 255]);
                }
            }
        } else {
            self.sample_stripes((bgra, mips), [width, height], [w, h], |x, y, bin| {
                if self.zones.contains_bin(bin) {
                    pixels.put_pixel(x, y, Rgba([0, 0, 255, 210]));
                }
            });
        }
        pixels
    }

    fn sample_stripes(
        self,
        (bgra, mips): (&[u8], &Mips),
        [width, height]: [u32; 2],
        [w, h]: [u32; 2],
        mut visit: impl FnMut(u32, u32, usize),
    ) {
        let [vw, vh] = self.extent;
        let tone = if self.grayscale { jpeg_gray } else { luma_bin };
        let [cx, cy] = self.camera.center;
        let step_x = vw as f32 / w as f32 / self.camera.zoom;
        let step_y = vh as f32 / h as f32 / self.camera.zoom;
        let sampler = mips.sampler(bgra, [width, height], step_x.max(step_y));
        for y in 0..h {
            let sy = cy + (y as f32 + 0.5 - h as f32 * 0.5) * step_y;
            if !(0.0..height as f32).contains(&sy) {
                continue;
            }
            // Without a curve, visit only stripe positions.
            let stride = STRIPE_SPACING;
            let start = (stride - y % stride) % stride;
            for x in (start..w).step_by(stride as usize) {
                let sx = cx + (x as f32 + 0.5 - w as f32 * 0.5) * step_x;
                if !(0.0..width as f32).contains(&sx) {
                    continue;
                }
                let bin = sampler.tone(sx / width as f32, sy / height as f32, tone);
                visit(x, y, bin);
            }
        }
    }
}
