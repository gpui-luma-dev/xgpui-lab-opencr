//! JPEGs are already developed. Decode and orient them once for the GPUI image atlas.
use std::{path::Path, sync::Arc};
use anyhow::{Context, Result};
use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader};

pub(super) struct Jpeg {
    pub size: [u32; 2],
    pub image: Arc<RenderImage>,
}

impl Jpeg {
    pub fn open(path: &Path) -> Result<Self> {
        let mut reader = ImageReader::open(path).with_context(|| format!("open {}", path.display()))?;
        reader.set_format(image::ImageFormat::Jpeg);
        let mut decoder = reader.into_decoder()?;
        let orientation = decoder.orientation()?;
        let mut photo = DynamicImage::from_decoder(decoder)?;
        photo.apply_orientation(orientation);
        let mut pixels = photo.into_rgba8();
        let size = [pixels.width(), pixels.height()];
        // GPUI's atlas expects BGRA.
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Ok(Self { size, image: Arc::new(RenderImage::new([Frame::new(pixels)])) })
    }
}

#[cfg(test)]
mod tests {
    use crate::viewport::{State, Viewport};

    #[test]
    fn opens_jpeg_in_the_viewport() {
        let fixture = std::env::var_os("OPENCR_JPEG").map(std::path::PathBuf::from);
        let path = fixture
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join(format!("bwlab-{}.JPEG", std::process::id())));
        if fixture.is_none() {
            image::RgbImage::from_pixel(12, 8, image::Rgb([240_u8, 20, 5])).save(&path).unwrap();
        }
        let mut app = gpui::TestAppContext::single();
        app.update(|cx| xgpui_luma::init(cx).unwrap());
        let (view, cx) = app.add_window_view(|_, _| {
            Viewport::new(crate::theme::default_look()).with_locked_center().with_jpeg_support()
        });
        view.update(cx, |viewport, cx| {
            viewport.set_histogram_visible(false, cx);
            viewport.open_path(path.clone(), cx);
        });
        cx.run_until_parked();
        let start = std::time::Instant::now();
        view.update(cx, |viewport, cx| {
            assert!(viewport.histogram().is_none());
            viewport.set_histogram_visible(true, cx);
            assert!(viewport.histogram().is_none(), "counting must not block the UI");
        });
        cx.run_until_parked();
        cx.read(|cx| {
            let viewport = view.read(cx);
            assert!(matches!(viewport.state(), State::Ready { .. }), "{:?}", viewport.state());
            let jpeg = viewport.jpeg.as_ref().unwrap();
            assert_eq!(viewport.shown_size(), Some(jpeg.size));
            let samples = viewport.histogram().unwrap().total();
            if fixture.is_none() {
                assert_eq!(samples, 96);
                assert_eq!(jpeg.size, [12, 8]);
                let pixel = jpeg.image.as_bytes(0).unwrap();
                assert!(pixel[0] < 15 && pixel[2] > 230 && pixel[3] == 255);
            } else {
                eprintln!("JPEG {:?}, {samples} histogram samples in {:?}", jpeg.size, start.elapsed());
            }
        });
        if fixture.is_none() {
            std::fs::remove_file(path).unwrap();
        }
    }
}
