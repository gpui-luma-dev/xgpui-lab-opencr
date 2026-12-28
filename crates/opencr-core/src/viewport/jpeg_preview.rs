//! JPEG screen-space preview. Neutral photos only need the transparent hatch layer.
//! Only one job runs. A zoom or selection change replaces the pending request.
use std::sync::Arc;
use gpui::{Context, RenderImage, Task};
use image::{Frame, Rgba, RgbaImage};
use crate::engine::histogram::{BINS, Zones, jpeg_gray, luma_bin};
use super::{Camera, Viewport};
use crate::engine::levels::Levels;

#[derive(Default)]
pub(super) struct Preview {
    pub selected: Zones,
    pub image: Option<Arc<RenderImage>>,
    requested: Option<Request>,
    tones: Option<Vec<u16>>,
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
        if !keep && let Some(old) = self.jpeg_preview.image.take() {
            cx.drop_image(old, None);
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
        let worker = cx.background_executor().spawn(async move {
            let pixels = request.render(source.as_bytes(0).expect("JPEG frame"), size, &mut tones);
            (Arc::new(RenderImage::new([Frame::new(pixels)])), tones)
        });
        self.jpeg_preview.task = Some(cx.spawn(async move |this, cx| {
            let (image, tones) = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.jpeg_preview.task = None;
                let latest = this.jpeg_preview.requested;
                // During continuous dragging, show intermediate frames for the same camera.
                if latest.is_some_and(|next| next == request || next.same_view(request)) {
                    this.jpeg_preview.tones = tones;
                    if let Some(old) = this.jpeg_preview.image.replace(image) {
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
    fn same_view(self, other: Self) -> bool {
        self.levels != Levels::default()
            && other.levels != Levels::default()
            && self == Self { levels: self.levels, ..other }
    }

    fn render(self, bgra: &[u8], [width, height]: [u32; 2], cache: &mut Option<Vec<u16>>) -> RgbaImage {
        // Cap the texture independently of the source resolution and Retina scale.
        let [vw, vh] = self.extent;
        let scale = (1920.0 / vw.max(vh) as f32).min(1.0);
        let [w, h] = self.extent.map(|n| (n as f32 * scale).round().max(1.0) as u32);
        let adjusted = self.levels != Levels::default();
        let mut pixels = RgbaImage::new(w, h);
        if adjusted {
            // Reuse the visible grayscale samples throughout a drag. 256 marks the surround.
            let tones = cache.get_or_insert_with(|| {
                let mut tones = vec![256; (w * h) as usize];
                self.sample(bgra, [width, height], [w, h], 1, |x, y, bin| tones[(y * w + x) as usize] = bin as u16);
                tones
            });
            let table = self.levels.table();
            for (i, (&bin, pixel)) in tones.iter().zip(pixels.chunks_exact_mut(4)).enumerate() {
                if bin == 256 {
                    continue;
                }
                let gray = table[bin as usize];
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
            self.sample(bgra, [width, height], [w, h], 12, |x, y, bin| {
                if self.zones.contains(bin * Zones::COUNT / BINS) {
                    pixels.put_pixel(x, y, Rgba([0, 0, 255, 210]));
                }
            });
        }
        pixels
    }

    fn sample(
        self,
        bgra: &[u8],
        [width, height]: [u32; 2],
        [w, h]: [u32; 2],
        stride: u32,
        mut visit: impl FnMut(u32, u32, usize),
    ) {
        let [vw, vh] = self.extent;
        let tone = if self.grayscale { jpeg_gray } else { luma_bin };
        let [cx, cy] = self.camera.center;
        let step_x = vw as f32 / w as f32 / self.camera.zoom;
        let step_y = vh as f32 / h as f32 / self.camera.zoom;
        for y in 0..h {
            let sy = cy + (y as f32 + 0.5 - h as f32 * 0.5) * step_y;
            if !(0.0..height as f32).contains(&sy) {
                continue;
            }
            // Without a curve, visit only stripe positions.
            let start = (stride - y % stride) % stride;
            for x in (start..w).step_by(stride as usize) {
                let sx = cx + (x as f32 + 0.5 - w as f32 * 0.5) * step_x;
                if !(0.0..width as f32).contains(&sx) {
                    continue;
                }
                let index = (sy as usize * width as usize + sx as usize) * 4;
                let bin = tone(bgra[index + 2] as usize, bgra[index + 1] as usize, bgra[index] as usize);
                visit(x, y, bin);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mask = request.render(&photo, [36, 12], &mut None);
        let marked = |x, y| mask.get_pixel(x, y)[3] > 0;
        assert!(!marked(0, 0) && !marked(48, 0));
        assert!(marked(12, 0) && marked(36, 0) && !marked(24, 0));
        assert!(marked(23, 1) && !marked(23, 0));
        // Lifting the black point clips the first patch and moves it out of zone 4.
        request.levels.move_to(crate::engine::levels::Handle::Black, 0.45);
        let edited = request.render(&photo, [36, 12], &mut None);
        assert_eq!(edited.get_pixel(12, 0).0, [0, 0, 0, 255]);
        assert_eq!(edited.get_pixel(0, 0)[3], 0);
        assert_eq!(edited.get_pixel(25, 0)[0], request.levels.table()[128]);
        request.levels = Levels::default();
        request.camera.zoom = 6.0;
        assert!(request.render(&photo, [36, 12], &mut None).pixels().all(|p| p[3] == 0));
    }
}
