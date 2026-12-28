//! JPEG screen-space preview. Neutral photos only need the transparent hatch layer.
//! Only one job runs. A zoom or selection change replaces the pending request.
use std::sync::Arc;
use gpui::{Context, RenderImage, Task};
use image::{Frame, Rgba, RgbaImage};
use crate::engine::histogram::{BINS, Zones, jpeg_gray, luma_bin};
use super::jpeg_tones::{Tones, preview_size};
use super::{Camera, Viewport, jpeg_mips::Mips};
use crate::engine::levels::Levels;

#[derive(Default)]
pub(super) struct Preview {
    pub selected: Zones,
    image: Option<(Request, Arc<RenderImage>)>,
    pub(super) overview: Option<Arc<RenderImage>>,
    pub(super) mips: Arc<Mips>,
    requested: Option<Request>,
    tones: Option<Tones>,
    task: Option<Task<()>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Request {
    levels: Levels,
    grayscale: bool,
    photo: gpui::ImageId,
    camera: Camera,
    extent: [u32; 2],
    zones: Zones,
}

impl Viewport {
    // A completed frame covers the source rectangle of its own camera. Reproject
    // that rectangle while the worker catches up, even across several scroll events.
    pub(super) fn jpeg_overlay(
        &self,
        bounds: gpui::Bounds<gpui::Pixels>,
    ) -> Option<(gpui::Bounds<gpui::Pixels>, Arc<RenderImage>)> {
        let (frame, image) = self.jpeg_preview.image.as_ref()?;
        let ratio = self.camera.zoom / frame.camera.zoom;
        let origin = |axis: usize| {
            self.window_length(frame.camera.center[axis] - self.camera.center[axis])
                - gpui::px(frame.extent[axis] as f32 * 0.5 * ratio / self.scale)
        };
        let size = frame.extent.map(|v| gpui::px(v as f32 * ratio / self.scale));
        let target =
            gpui::Bounds::new(bounds.center() + gpui::point(origin(0), origin(1)), gpui::size(size[0], size[1]));
        Some((target, image.clone()))
    }

    pub fn set_zone_mask(&mut self, zones: Zones, cx: &mut Context<Self>) {
        if self.jpeg_preview.selected != zones {
            self.jpeg_preview.selected = zones;
            self.render_frame(cx);
            cx.notify();
        }
    }

    pub(super) fn refresh_jpeg_preview(&mut self, zones: Zones, cx: &mut Context<Self>) {
        let levels = if self.show_original {
            Levels::default()
        } else {
            self.levels
        };
        let request = self
            .jpeg
            .as_ref()
            .filter(|_| (zones.bits() != 0 || levels != Levels::default()) && !self.extent.contains(&0))
            .map(|jpeg| Request {
                levels,
                grayscale: self.jpeg_grayscale(),
                photo: jpeg.image.id,
                camera: self.camera,
                extent: self.extent,
                zones,
            });
        if self.jpeg_preview.requested == request {
            return;
        }
        let keep = request.zip(self.jpeg_preview.requested).is_some_and(|(a, b)| a.same_view(b));
        self.jpeg_preview.requested = request;
        if !keep {
            self.jpeg_preview.tones = None;
        }
        if let Some((frame, _)) = &self.jpeg_preview.image
            && !request.is_some_and(|next| next.can_display(*frame))
            && let Some((_, old)) = self.jpeg_preview.image.take()
        {
            cx.drop_image(old, None);
            if let Some(overview) = self.jpeg_preview.overview.take() {
                cx.drop_image(overview, None);
            }
        }
        if self.jpeg_preview.task.is_none() {
            self.start_jpeg_preview(cx);
        }
    }

    fn start_jpeg_preview(&mut self, cx: &mut Context<Self>) {
        let (Some(request), Some(jpeg)) = (self.jpeg_preview.requested, &self.jpeg) else {
            return;
        };
        let source = jpeg.image.clone();
        let size = jpeg.size;
        let mut tones = self.jpeg_preview.tones.take();
        let mips = self.jpeg_preview.mips.clone();
        let cached_overview = self
            .jpeg_preview
            .overview
            .clone()
            .filter(|_| self.jpeg_preview.image.as_ref().is_some_and(|(frame, _)| frame.levels == request.levels));
        let worker = cx.background_executor().spawn(async move {
            let bytes = source.as_bytes(0).expect("JPEG frame");
            let wrap = |pixels| Arc::new(RenderImage::new([Frame::new(pixels)]));
            let pixels = request.render(bytes, size, &mut tones, &mips);
            let overview = cached_overview.or_else(|| {
                (request.levels != Levels::default())
                    .then(|| wrap(mips.overview(bytes, size, &request.levels.table(), request.grayscale)))
            });
            (wrap(pixels), tones, overview)
        });
        self.jpeg_preview.task = Some(cx.spawn(async move |this, cx| {
            let (image, tones, overview) = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.jpeg_preview.task = None;
                let latest = this.jpeg_preview.requested;
                // A frame can follow the live camera, but its sampled tones belong
                // exclusively to the camera that generated them.
                if let Some(next) = latest
                    && next.can_display(request)
                {
                    if next == request || next.same_view(request) {
                        this.jpeg_preview.tones = tones;
                    }
                    if let Some(overview) = overview
                        && !this.jpeg_preview.overview.as_ref().is_some_and(|old| Arc::ptr_eq(old, &overview))
                        && let Some(old) = this.jpeg_preview.overview.replace(overview)
                    {
                        cx.drop_image(old, None);
                    }
                    if let Some((_, old)) = this.jpeg_preview.image.replace((request, image)) {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                }
                if latest != Some(request) {
                    this.start_jpeg_preview(cx);
                }
            });
        }));
    }
}

impl Request {
    fn can_display(self, other: Self) -> bool {
        self == other
            || (self.levels != Levels::default()
                && other.levels != Levels::default()
                && self.photo == other.photo
                && self.grayscale == other.grayscale
                && self.zones == other.zones)
    }

    fn same_view(self, other: Self) -> bool {
        self.levels != Levels::default()
            && other.levels != Levels::default()
            && self == Self { levels: self.levels, ..other }
    }

    fn render(self, bgra: &[u8], [width, height]: [u32; 2], cache: &mut Option<Tones>, mips: &Mips) -> RgbaImage {
        let adjusted = self.levels != Levels::default();
        let [w, h] = preview_size(self.extent, adjusted);
        let mut pixels = RgbaImage::new(w, h);
        if adjusted {
            let tones = cache.get_or_insert_with(|| {
                Tones::sample(bgra, [width, height], self.camera, self.extent, [w, h], self.grayscale)
            });
            let table = Tones::table(self.levels);
            for (i, (tone, pixel)) in tones.iter().zip(pixels.chunks_exact_mut(4)).enumerate() {
                let Some(gray) = tone.map(|index| table[index]) else {
                    continue;
                };
                if self.zones.bits() != 0
                    && (i as u32 % w + i as u32 / w).is_multiple_of(12)
                    && self.zones.contains(gray as usize * Zones::COUNT / BINS)
                {
                    let dim = gray / 6;
                    pixel.copy_from_slice(&[dim, dim, 213 + dim, 255]);
                } else {
                    pixel.copy_from_slice(&[gray, gray, gray, 255]);
                }
            }
        } else {
            self.sample_stripes((bgra, mips), [width, height], [w, h], |x, y, bin| {
                if self.zones.contains(bin * Zones::COUNT / BINS) {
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
            let stride = 12;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_preserves_one_pixel_detail_on_a_retina_viewport() {
        let mut levels = Levels::default();
        levels.move_to(crate::engine::levels::Handle::Shadows, 0.32);
        let request = Request {
            levels,
            grayscale: true,
            photo: gpui::ImageId(1),
            camera: Camera { center: [2048., 2.], zoom: 1. },
            extent: [4096, 4],
            zones: Zones::default(),
        };
        let photo = RgbaImage::from_fn(4096, 4, |x, _| {
            let v = if x % 2 == 0 { 64 } else { 192 };
            Rgba([v, v, v, 255])
        });
        let frame = request.render(&photo, request.extent, &mut None, &Mips::default());
        assert_eq!(frame.dimensions(), photo.dimensions());
        let table = levels.table();
        for (src, dst) in photo.pixels().zip(frame.pixels()) {
            assert_eq!(dst[0], table[src[0] as usize]);
        }
    }

    #[test]
    fn jpeg_zoom_keeps_adjusted_pixels_until_the_new_frame_arrives() {
        use gpui::AppContext;
        use crate::viewport::{Photo, jpeg::Jpeg};
        let app = gpui::TestAppContext::single();
        let view = app.update(|cx| cx.new(|_| Viewport::new(crate::theme::default_look()).with_monochrome_default()));
        app.update(|cx| {
            view.update(cx, |v, cx| {
                v.extent = [32, 32];
                let pixels = RgbaImage::from_pixel(32, 32, Rgba([128, 128, 128, 255]));
                let image = Arc::new(RenderImage::new([Frame::new(pixels)]));
                v.install(Photo::Jpeg(Jpeg { image, size: [32, 32] }), cx).unwrap();
                let mut levels = Levels::default();
                levels.move_to(crate::engine::levels::Handle::Black, 0.4);
                v.set_levels(levels, cx);
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            view.update(cx, |v, cx| {
                assert!(v.jpeg_preview.image.is_some());
                let bounds = gpui::Bounds::new(Default::default(), gpui::size(gpui::px(32.), gpui::px(32.)));
                v.scale = 1.;
                v.camera.zoom *= 1.02;
                v.render_frame(cx);
                let (target, _) = v.jpeg_overlay(bounds).expect("zoom exposed the neutral image");
                assert_eq!(target.center(), bounds.center());
                assert_eq!(target.size.width, gpui::px(32. * 1.02));
                v.camera.zoom /= 2.;
                v.render_frame(cx);
                let (target, _) = v.jpeg_overlay(bounds).unwrap();
                assert_eq!(target.size.width, gpui::px(32. * 0.51));
                let cover = v.jpeg_preview.overview.as_ref().unwrap();
                assert_eq!(cover.as_bytes(0).unwrap()[0], v.levels.table()[128]);
            })
        });
        app.run_until_parked();
        app.update(|cx| {
            view.update(cx, |v, cx| {
                assert!(v.jpeg_preview.image.is_some());
                v.set_levels(Levels::default(), cx);
                assert!(v.jpeg_preview.image.is_none());
                assert!(v.jpeg_preview.overview.is_none());
            })
        });
    }

    #[test]
    fn jpeg_stripes_follow_selected_tones_and_camera_without_marking_the_surround() {
        let mut zones = Zones::default();
        zones.toggle(4);
        zones.toggle(6);
        let mut request = Request {
            levels: Levels::default(),
            grayscale: true,
            photo: gpui::ImageId(1),
            camera: Camera { center: [18.0, 6.0], zoom: 1.0 },
            extent: [60, 12],
            zones,
        };
        let mut photo = RgbaImage::new(36, 12);
        for (x, _, pixel) in photo.enumerate_pixels_mut() {
            let v = [102, 128, 153][x as usize / 12];
            *pixel = Rgba([v, v, v, 255]);
        }
        let mask = request.render(&photo, [36, 12], &mut None, &Mips::default());
        let marked = |x, y| mask.get_pixel(x, y)[3] > 0;
        assert!(!marked(0, 0) && !marked(48, 0));
        assert!(marked(12, 0) && marked(36, 0) && !marked(24, 0));
        assert!(marked(23, 1) && !marked(23, 0));
        // Lifting the black point clips the first patch and moves it out of zone 4.
        request.levels.move_to(crate::engine::levels::Handle::Black, 0.45);
        let edited = request.render(&photo, [36, 12], &mut None, &Mips::default());
        assert_eq!(edited.get_pixel(12, 0).0, [0, 0, 0, 255]);
        assert_eq!(edited.get_pixel(0, 0)[3], 0);
        assert_eq!(edited.get_pixel(25, 0)[0], request.levels.table()[128]);
        request.levels = Levels::default();
        request.camera.zoom = 6.0;
        assert!(request.render(&photo, [36, 12], &mut None, &Mips::default()).pixels().all(|p| p[3] == 0));
    }
}
