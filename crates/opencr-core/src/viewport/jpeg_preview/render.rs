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
    pub(super) fn render(self, bgra: &[u8], size: [u32; 2], cache: &mut Option<Tones>, mips: &Mips) -> RgbaImage {
        self.raster(bgra, size, cache, mips, false)
    }

    pub(in crate::viewport) fn raster(
        self,
        bgra: &[u8],
        [width, height]: [u32; 2],
        cache: &mut Option<Tones>,
        mips: &Mips,
        full: bool,
    ) -> RgbaImage {
        let adjusted = full || self.mask.is_some() || self.levels != Levels::default();
        let [w, h] = if full {
            self.extent
        } else {
            preview_size(self.extent, self.needs_tones())
        };
        let mut pixels = RgbaImage::new(w, h);
        if full || self.needs_tones() {
            let tones = cache.get_or_insert_with(|| {
                Tones::sample(bgra, [width, height], self.camera, self.extent, [w, h], self.grayscale)
            });
            let table = Tones::table(self.levels);
            let ramp = crate::engine::gradient::Ramp::new(self.mask, [width, height]);
            let ramps = self.layers.ramps(self.mask, [width, height]);
            let step = [
                self.extent[0] as f32 / w as f32 / self.camera.zoom,
                self.extent[1] as f32 / h as f32 / self.camera.zoom,
            ];
            for (i, (tone, pixel)) in tones.iter().zip(pixels.chunks_exact_mut(4)).enumerate() {
                let Some(index) = tone else { continue };
                let mut weight = 0.;
                let mut gray = table[index];
                if self.mask.is_some() {
                    let x = self.camera.center[0] + ((i as u32 % w) as f32 + 0.5 - w as f32 * 0.5) * step[0];
                    let y = self.camera.center[1] + ((i as u32 / w) as f32 + 0.5 - h as f32 * 0.5) * step[1];
                    if self.preview {
                        weight = ramp.weight(x, y);
                    }
                    gray = table[Tones::adjusted_index(index, &ramps, x, y)];
                }
                if self.preview {
                    let alpha = weight * 0.55;
                    let dim = (gray as f32 * (1. - alpha)).round() as u8;
                    pixel.copy_from_slice(&[dim, dim, dim.saturating_add((255. * alpha).round() as u8), 255]);
                } else if let Some(color) = warning(gray, self.clipping) {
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
