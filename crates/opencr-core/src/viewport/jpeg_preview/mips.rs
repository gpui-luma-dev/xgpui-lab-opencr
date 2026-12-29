//! Source-space filtering for the bounded JPEG worker. Never build a pyramid per zoom.
use std::sync::OnceLock;
use gpui::ImageTextureData;
use image::{
    ImageBuffer, Rgba,
    imageops::{sample_bilinear, thumbnail},
};

type Raster<'a> = ImageBuffer<Rgba<u8>, &'a [u8]>;

#[derive(Default)]
pub(super) struct Mips(OnceLock<ImageTextureData>);

pub(super) struct Sampler<'a> {
    fine: Raster<'a>,
    coarse: Option<(Raster<'a>, f32)>,
}

impl Mips {
    // Supply the whole photo under a cropped preview during zoom-out.
    pub fn overview(&self, bytes: &[u8], [w, h]: [u32; 2], request: super::Request) -> image::RgbaImage {
        let source = Raster::from_raw(w, h, bytes).expect("decoded JPEG");
        let chain = self.chain(&source);
        let i = (0..chain.levels().len()).find(|i| chain.width().max(chain.height()) >> i <= 640).unwrap();
        let mut pixels = image::RgbaImage::from_raw(
            (chain.width() >> i).max(1),
            (chain.height() >> i).max(1),
            chain.levels()[i].clone(),
        )
        .expect("validated mip dimensions");
        let table = request.levels.table();
        let ramp = crate::engine::gradient::Ramp::new(request.mask, [pixels.width(), pixels.height()]);
        let tone = if request.grayscale {
            crate::engine::histogram::jpeg_gray
        } else {
            crate::engine::histogram::luma_bin
        };
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            let [b, g, r, _] = pixel.0;
            let gray = table
                [ramp.adjust_gray(tone(r.into(), g.into(), b.into()), ramp.weight(x as f32 + 0.5, y as f32 + 0.5))];
            *pixel = Rgba(super::render::warning(gray, request.clipping).unwrap_or([gray, gray, gray, 255]));
        }
        pixels
    }

    fn chain(&self, source: &Raster<'_>) -> &ImageTextureData {
        let (w, h) = source.dimensions();
        // The SDK limits a complete RGBA chain to 64 MiB. Retain the original
        // separately for close views and cap the reduced chain at 1920 pixels.
        // JPEG is opaque and filtering is channel-wise, so BGRA order is preserved.
        self.0.get_or_init(|| {
            let divisor = w.max(h).div_ceil(1920);
            let (mw, mh) = ((w / divisor).max(1), (h / divisor).max(1));
            let base = if divisor == 1 {
                source.as_raw().to_vec()
            } else {
                thumbnail(source, mw, mh).into_raw()
            };
            xgpui_media::mipmapped_rgba8(mw, mh, base).expect("bounded JPEG mip chain")
        })
    }

    pub fn sampler<'a>(&'a self, bytes: &'a [u8], [w, h]: [u32; 2], footprint: f32) -> Sampler<'a> {
        let source = Raster::from_raw(w, h, bytes).expect("decoded JPEG");
        if footprint <= 1. || w.max(h) == 1 {
            return Sampler { fine: source, coarse: None };
        }
        let chain = self.chain(&source);
        let level = |i: usize| {
            Raster::from_raw((chain.width() >> i).max(1), (chain.height() >> i).max(1), &chain.levels()[i])
                .expect("validated mip dimensions")
        };
        let first = w.max(h) as f32 / chain.width().max(chain.height()) as f32;
        if footprint < first {
            return Sampler { fine: source, coarse: Some((level(0), footprint.log2() / first.log2())) };
        }
        let lod = (footprint / first).log2().min((chain.levels().len() - 1) as f32);
        let lo = lod as usize;
        Sampler { fine: level(lo), coarse: (lod.fract() > 0.).then(|| (level(lo + 1), lod.fract())) }
    }
}

impl Sampler<'_> {
    pub fn tone(&self, u: f32, v: f32, convert: fn(usize, usize, usize) -> usize) -> usize {
        let read = |image: &Raster<'_>| {
            let Rgba([b, g, r, _]) = sample_bilinear(image, u, v).expect("inside JPEG");
            convert(r.into(), g.into(), b.into())
        };
        let a = read(&self.fine);
        match &self.coarse {
            Some((image, t)) => (a as f32 + (read(image) as f32 - a as f32) * t).round() as usize,
            None => a,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::histogram::jpeg_gray;

    #[test]
    fn checkerboard_blends_continuously_through_mip_boundaries() {
        let image = image::RgbaImage::from_fn(8, 8, |x, y| {
            let gray = if (x + y) % 2 == 0 { 0 } else { 255 };
            Rgba([gray, gray, gray, 255])
        });
        let mips = Mips::default();
        let sample = |footprint, u| mips.sampler(&image, [8, 8], footprint).tone(u, 0.0625, jpeg_gray);
        assert_eq!(sample(1., 0.0625), 0);
        assert!(sample(1., 0.125).abs_diff(128) <= 1);
        let averaged = sample(2., 0.0625);
        assert!(averaged.abs_diff(188) <= 1);
        assert_eq!(sample(2., 0.1875), averaged);
        assert!(sample(1.999, 0.0625).abs_diff(sample(2.001, 0.0625)) <= 1);
        assert_eq!(sample(16., 0.0625), averaged);
    }
}
