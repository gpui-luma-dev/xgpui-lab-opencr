//! Original Image shares the JPEG atlas entry. A RAW photo needs one small as-shot render.
use std::sync::Arc;

use gpui::{Context, RenderImage, Task};
use image::{Frame, RgbaImage};

use super::{State, Viewport};
use crate::engine::{capture, gpu::View};

#[derive(Default)]
pub(super) struct Original {
    visible: bool,
    thumbnail: Option<Arc<RenderImage>>,
    task: Option<Task<()>>,
}

impl Original {
    pub fn clear(&mut self, cx: &mut Context<Viewport>) {
        // Dropping the foreground task prevents an old readback from updating the next photo.
        self.task = None;
        if let Some(old) = self.thumbnail.take() {
            cx.drop_image(old, None);
        }
    }
}

impl Viewport {
    pub fn original_thumbnail(&self) -> Option<Arc<RenderImage>> {
        if !matches!(self.state, State::Ready { .. }) {
            return None;
        }
        self.jpeg.as_ref().map(|jpeg| jpeg.image.clone()).or_else(|| self.original.thumbnail.clone())
    }

    pub fn set_original_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.original.visible != visible {
            self.original.visible = visible;
            self.request_original(cx);
        }
    }

    pub(super) fn request_original(&mut self, cx: &mut Context<Self>) {
        let Some(develop) = &self.develop else { return };
        if !self.original.visible
            || self.original.task.is_some()
            || self.original.thumbnail.is_some()
            || !matches!(self.state, State::Ready { .. })
        {
            return;
        }
        let adjust = self.file_adjustments();
        let size = adjust.geometry.frame(self.source).size;
        let zoom = (512.0 / size[0].max(size[1]) as f32).min(1.0);
        let view = View {
            viewport: size.map(|n| (n as f32 * zoom).round().max(1.0) as u32),
            center: size.map(|n| n as f32 * 0.5),
            zoom,
            adjust,
            overlay: None,
        };
        let read = match capture::start(develop, &view) {
            Ok(read) => read,
            Err(error) => {
                log::warn!("original thumbnail unavailable: {error:#}");
                return;
            }
        };
        let worker = cx.background_executor().spawn(async move { read().map(thumbnail) });
        self.original.task = Some(cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.original.task = None;
                match result {
                    Ok(image) => {
                        this.original.thumbnail = Some(image);
                        cx.notify();
                    }
                    Err(error) => log::warn!("original thumbnail readback failed: {error:#}"),
                }
            });
        }));
    }
}

fn thumbnail(mut shot: capture::Capture) -> Arc<RenderImage> {
    // Capture produces sRGB RGBA. GPUI's atlas stores BGRA.
    for pixel in shot.rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let pixels = RgbaImage::from_raw(shot.width, shot.height, shot.rgba).expect("RGBA capture");
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext;
    use crate::viewport::{Photo, jpeg::Jpeg};

    #[test]
    fn thumbnail_preserves_color_and_opacity_in_atlas_order() {
        let shot = capture::Capture { width: 1, height: 1, rgba: vec![230, 50, 15, 255] };
        assert_eq!(thumbnail(shot).as_bytes(0).unwrap(), &[15, 50, 230, 255]);
    }

    #[test]
    fn monochrome_jpeg_shares_its_color_original_and_counts_displayed_gray() {
        let app = gpui::TestAppContext::single();
        let photo =
            Arc::new(RenderImage::new([Frame::new(RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 255, 255])))]));
        let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
        app.update(|cx| {
            view.update(cx, |v, cx| {
                v.install(Photo::Jpeg(Jpeg { image: photo.clone(), size: [4, 4] }), cx);
                assert!(v.jpeg_grayscale());
                assert!(Arc::ptr_eq(&v.original_thumbnail().unwrap(), &photo));
                v.request_histogram(cx);
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            view.update(cx, |v, cx| {
                for bins in &v.histogram().unwrap().channels {
                    assert_eq!(bins[54], 16);
                }
                v.apply_edit(crate::editor::Edit::Set(crate::editor::Field::Brightness, 42), cx);
                v.toggle_original(cx);
                assert!(!v.jpeg_grayscale());
                v.file_name = Some("original.jpg".into());
                v.open_path("/nonexistent/next.dng".into(), cx);
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            let v = view.read(cx);
            assert!(matches!(v.state(), State::Ready { .. }));
            assert_eq!(v.file_name().unwrap().as_ref(), "original.jpg");
            assert!(v.editor_snapshot().modified && v.editor_snapshot().undo.is_some());
            assert_eq!(v.active_basic().brightness, 42);
            assert!(Arc::ptr_eq(&v.original_thumbnail().unwrap(), &photo));
            assert!(v.histogram().is_some());
        });
    }

    #[test]
    #[ignore = "needs OPENCR_DNG and a GPU"]
    fn visible_original_panel_receives_the_new_raw_photo() {
        let Some(path) = std::env::var_os("OPENCR_DNG") else {
            return;
        };
        let app = gpui::TestAppContext::single();
        let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
        app.update(|cx| {
            view.update(cx, |v, cx| {
                v.set_original_visible(true, cx);
                v.open_path(path.into(), cx);
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            let v = view.read(cx);
            assert!(matches!(v.state(), State::Ready { .. }), "{:?}", v.state());
            let image = v.original_thumbnail().expect("already visible panel needs a thumbnail after loading");
            assert!(!image.as_bytes(0).unwrap().is_empty());
        });
    }

    #[test]
    #[ignore = "needs OPENCR_DNG and a GPU"]
    fn raw_original_is_rendered_on_demand_and_cached_in_color() {
        let Some(path) = std::env::var_os("OPENCR_DNG") else {
            return;
        };
        let app = gpui::TestAppContext::single();
        let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
        app.update(|cx| {
            view.update(cx, |v, cx| {
                v.set_histogram_visible(false, cx);
                v.open_path(path.into(), cx);
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            view.update(cx, |v, cx| {
                assert!(matches!(v.state(), State::Ready { .. }), "{:?}", v.state());
                assert_eq!(v.adjustments().saturation, -1.0);
                assert!(v.original_thumbnail().is_none());
                v.set_original_visible(true, cx);
                assert!(v.original.task.is_some());
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            view.update(cx, |v, cx| {
                let image = v.original_thumbnail().unwrap();
                let size = image.size(0);
                assert!(size.width.0.max(size.height.0) <= 512);
                let pixels = image.as_bytes(0).unwrap();
                eprintln!(
                    "DNG thumbnail {size:?}, color pixels {}",
                    pixels.chunks_exact(4).filter(|p| p[0].abs_diff(p[2]) > 8).count()
                );
                v.set_original_visible(false, cx);
                v.set_original_visible(true, cx);
                assert!(Arc::ptr_eq(&image, &v.original_thumbnail().unwrap()));
                assert!(v.original.task.is_none());
            })
        });
    }
}
