//! Match the neutral JPEG sprite's bilinear filtering at physical pixel centers.
//! A curve edit reuses these samples. Only changing the view requires another pass.
use crate::viewport::Camera;
use crate::engine::{
    histogram::{jpeg_gray_f32, luma_bin},
    levels::Levels,
};

// Keep four fractional bits through sampling, then round once after applying Levels.
const STEPS: usize = 16;
const LAST: usize = 255 * STEPS;
const OUTSIDE: u16 = u16::MAX;

pub(super) struct Tones(Vec<u16>);

pub(super) fn preview_size(extent: [u32; 2], adjusted: bool) -> [u32; 2] {
    let [w, h] = extent;
    // Allow native 6K while bounding the tone cache and RGBA frame on larger desktops.
    let scale = if adjusted {
        (24_000_000. / (w as f32 * h as f32)).sqrt().min(16384. / w.max(h) as f32)
    } else {
        1920. / w.max(h) as f32
    };
    extent.map(|n| (n as f32 * scale.min(1.)).round().max(1.) as u32)
}

#[derive(Clone, Copy)]
struct Sample {
    lo: usize,
    hi: usize,
    fraction: f32,
}

impl Sample {
    fn at(position: f32, length: u32) -> Option<Self> {
        if !(0.0..length as f32).contains(&position) {
            return None;
        }
        let center = (position - 0.5).max(0.);
        let lo = center as usize;
        Some(Self { lo, hi: (lo + 1).min(length as usize - 1), fraction: center.fract() })
    }

    fn mix(self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.fraction
    }
}

impl Tones {
    pub fn sample(
        bytes: &[u8],
        [width, height]: [u32; 2],
        camera: Camera,
        extent: [u32; 2],
        size: [u32; 2],
        grayscale: bool,
    ) -> Self {
        let axis = |i: u32, dim: usize, length: u32| {
            let step = extent[dim] as f32 / size[dim] as f32 / camera.zoom;
            Sample::at(camera.center[dim] + (i as f32 + 0.5 - size[dim] as f32 * 0.5) * step, length)
        };
        let [w, h] = size;
        let columns: Vec<_> = (0..w).map(|i| axis(i, 0, width)).collect();
        let mut tones = vec![OUTSIDE; (w * h) as usize];
        let row = |y: usize| &bytes[y * width as usize * 4..][..width as usize * 4];
        let gray = |row: &[u8], x: usize| {
            let p = &row[x * 4..];
            if grayscale {
                jpeg_gray_f32(p[2].into(), p[1].into(), p[0].into())
            } else {
                luma_bin(p[2].into(), p[1].into(), p[0].into()) as f32
            }
        };
        // Encoded grayscale and bilinear interpolation are both linear operations.
        for (j, out) in tones.chunks_exact_mut(w as usize).enumerate() {
            let Some(y) = axis(j as u32, 1, height) else { continue };
            let (upper, lower) = (row(y.lo), row(y.hi));
            for (dst, x) in out.iter_mut().zip(&columns) {
                let Some(x) = x else { continue };
                let horizontal = |r: &[u8]| x.mix(gray(r, x.lo), gray(r, x.hi));
                let tone = y.mix(horizontal(upper), horizontal(lower));
                *dst = (tone * STEPS as f32).round() as u16;
            }
        }
        Self(tones)
    }

    pub fn iter(&self) -> impl Iterator<Item = Option<usize>> + '_ {
        self.0.iter().map(|&tone| (tone != OUTSIDE).then_some(tone as usize))
    }

    pub fn adjusted_index(index: usize, ramp: &crate::engine::gradient::Ramp, weight: f32) -> usize {
        let gray = (index + STEPS / 2) / STEPS;
        let exposed = ramp.adjust_gray(gray, weight);
        if exposed == gray { index } else { exposed * STEPS }
    }

    pub fn table(levels: Levels) -> [u8; LAST + 1] {
        // Interpolate the same float entries as the RAW display shader.
        let lut = levels.float_table();
        std::array::from_fn(|i| {
            let lo = i / STEPS;
            let t = (i % STEPS) as f32 / STEPS as f32;
            let value = lut[lo] + (lut[(lo + 1).min(255)] - lut[lo]) * t;
            (value * 255.).round() as u8
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::levels::Handle;

    #[test]
    fn fit_view_filters_the_original_at_the_same_centers_as_the_neutral_sprite() {
        // A 4:1 reduction samples the middle two pixels of each group of four.
        // The outer columns would bleed into the result from a reduced overview.
        let pixels = [0, 60, 120, 0].repeat(2048).into_iter().flat_map(|v| [v, v, v, 255]).collect::<Vec<_>>();
        let size = [2048, 1];
        let camera = Camera { center: [4096., 0.5], zoom: 0.25 };
        let tones = Tones::sample(&pixels, [8192, 1], camera, size, size, true);
        assert!(tones.iter().all(|tone| tone == Some(90 * STEPS)));
    }

    #[test]
    fn steep_levels_keep_fractional_tones_until_output() {
        let mut levels = Levels::default();
        levels.move_to(Handle::Black, 0.45);
        levels.move_to(Handle::White, 0.55);
        let table = Tones::table(levels);
        let camera = Camera { center: [1., 0.5], zoom: 1. };
        let tones = Tones::sample(&[127, 127, 127, 255, 128, 128, 128, 255], [2, 1], camera, [1, 1], [1, 1], true);
        let gray = table[tones.iter().next().flatten().unwrap()];
        assert!(gray.abs_diff(128) <= 1);
        assert!(gray > levels.table()[127] && gray < levels.table()[128]);
    }

    #[test]
    fn adjusted_preview_is_native_through_6k_and_bounded_on_larger_displays() {
        assert_eq!(preview_size([6016, 3384], true), [6016, 3384]);
        let [w, h] = preview_size([16000, 12000], true);
        assert!(w * h < 24_010_000);
        assert!((w as f32 / h as f32 - 4. / 3.).abs() < 0.001);
    }
}
