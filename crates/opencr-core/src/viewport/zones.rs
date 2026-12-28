//! JPEGs bypass Develop, so paint a separate transparent screen-space mask.
//! Only one job runs. A zoom or selection change replaces the pending request.
use std::sync::Arc;
use gpui::{Context, RenderImage, Task};
use image::{Frame, Rgba, RgbaImage};
use crate::engine::histogram::{BINS, Zones, jpeg_gray, luma_bin};
use super::{Camera, Viewport};

#[derive(Default)]
pub(super) struct ZoneMask {
    pub selected: Zones,
    pub image: Option<Arc<RenderImage>>,
    requested: Option<Request>,
    task: Option<Task<()>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Request {
    grayscale: bool,
    photo: gpui::ImageId,
    camera: Camera,
    extent: [u32; 2],
    zones: Zones,
}

impl Viewport {
    pub fn set_zone_mask(&mut self, zones: Zones, cx: &mut Context<Self>) {
        if self.zone_mask.selected != zones {
            self.zone_mask.selected = zones;
            self.render_frame(cx);
            cx.notify();
        }
    }

    pub(super) fn refresh_zone_mask(&mut self, zones: Zones, cx: &mut Context<Self>) {
        let request =
            self.jpeg.as_ref().filter(|_| zones.bits() != 0 && !self.extent.contains(&0)).map(|jpeg| Request {
                grayscale: self.jpeg_grayscale(),
                photo: jpeg.image.id,
                camera: self.camera,
                extent: self.extent,
                zones,
            });
        if self.zone_mask.requested == request {
            return;
        }
        self.zone_mask.requested = request;
        if let Some(old) = self.zone_mask.image.take() {
            cx.drop_image(old, None);
        }
        if self.zone_mask.task.is_none() {
            self.start_zone_mask(cx);
        }
    }

    fn start_zone_mask(&mut self, cx: &mut Context<Self>) {
        let (Some(request), Some(jpeg)) = (self.zone_mask.requested, &self.jpeg) else {
            return;
        };
        let source = jpeg.image.clone();
        let size = jpeg.size;
        let worker = cx.background_executor().spawn(async move {
            let pixels = request.hatch(source.as_bytes(0).expect("JPEG frame"), size);
            Arc::new(RenderImage::new([Frame::new(pixels)]))
        });
        self.zone_mask.task = Some(cx.spawn(async move |this, cx| {
            let image = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.zone_mask.task = None;
                if this.zone_mask.requested == Some(request) {
                    this.zone_mask.image = Some(image);
                    cx.notify();
                } else {
                    this.start_zone_mask(cx);
                }
            });
        }));
    }
}

impl Request {
    fn hatch(self, bgra: &[u8], [width, height]: [u32; 2]) -> RgbaImage {
        // Cap the texture independently of the source resolution and Retina scale.
        let [vw, vh] = self.extent;
        let scale = (1920.0 / vw.max(vh) as f32).min(1.0);
        let [w, h] = self.extent.map(|n| (n as f32 * scale).round().max(1.0) as u32);
        let mut mask = RgbaImage::new(w, h);
        let tone = if self.grayscale { jpeg_gray } else { luma_bin };
        let [cx, cy] = self.camera.center;
        let step_x = vw as f32 / w as f32 / self.camera.zoom;
        let step_y = vh as f32 / h as f32 / self.camera.zoom;
        for y in 0..h {
            let sy = cy + (y as f32 + 0.5 - h as f32 * 0.5) * step_y;
            if !(0.0..height as f32).contains(&sy) {
                continue;
            }
            // Visit just the diagonal stripes, never the gaps.
            for x in ((12 - y % 12) % 12..w).step_by(12) {
                let sx = cx + (x as f32 + 0.5 - w as f32 * 0.5) * step_x;
                if !(0.0..width as f32).contains(&sx) {
                    continue;
                }
                let index = (sy as usize * width as usize + sx as usize) * 4;
                let bin = tone(bgra[index + 2] as usize, bgra[index + 1] as usize, bgra[index] as usize);
                if self.zones.contains(bin * Zones::COUNT / BINS) {
                    mask.put_pixel(x, y, Rgba([0, 0, 255, 210]));
                }
            }
        }
        mask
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
        let mask = request.hatch(&photo, [36, 12]);
        let marked = |x, y| mask.get_pixel(x, y)[3] > 0;
        assert!(!marked(0, 0) && !marked(48, 0));
        assert!(marked(12, 0) && marked(36, 0) && !marked(24, 0));
        assert!(marked(23, 1) && !marked(23, 0));
        request.camera.zoom = 6.0;
        assert!(request.hatch(&photo, [36, 12]).pixels().all(|p| p[3] == 0));
    }
}
