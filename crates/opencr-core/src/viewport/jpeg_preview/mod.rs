//! JPEG screen-space preview. Neutral photos use a transparent overlay.
//! Only one job runs. A zoom or selection change replaces the pending request.
mod mips;
mod render;
#[cfg(test)]
mod tests;
mod tones;

use std::sync::Arc;
use gpui::{App, Bounds, Context, Pixels, RenderImage, Task, point, px, size};
use image::Frame;

use super::{Camera, Viewport, editing::DESKTOP};
use crate::editor::TransactionId;
use crate::editor::operations::{Completion, OperationId, Outcome, Work};
use crate::engine::{histogram::Zones, levels::Levels};
use mips::Mips;
use tones::Tones;

#[derive(Default)]
pub(super) struct Preview {
    frame: Option<PreviewFrame>,
    mips: Arc<Mips>,
    requested: Option<Request>,
    pub(super) latest: Option<OperationId>,
    tones: Option<Tones>,
    task: Option<Task<()>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Request {
    mask: Option<crate::engine::gradient::GradientMask>,
    layers: crate::engine::gradient::GradientLayers,
    preview: bool,
    levels: Levels,
    grayscale: bool,
    clipping: bool,
    photo: gpui::ImageId,
    camera: Camera,
    extent: [u32; 2],
    zones: Zones,
}

/// Keep the overlay, its camera and the matching zoom-out fallback together.
struct PreviewFrame {
    draft: Option<(TransactionId, u64)>,
    request: Request,
    overlay: Arc<RenderImage>,
    overview: Option<Arc<RenderImage>>,
}

impl Preview {
    pub(super) fn overview(&self) -> Option<&Arc<RenderImage>> {
        self.frame.as_ref()?.overview.as_ref()
    }

    /// Discard the old photo immediately. An in-flight job retains its slot until
    /// completion, when its photo ID prevents it from publishing stale pixels.
    pub(super) fn reset_source(&mut self, cx: &mut App) {
        self.requested = None;
        self.latest = None;
        self.tones = None;
        self.mips = Arc::default();
        self.replace_frame(None, cx);
    }

    pub(super) fn end_draft(&mut self, id: TransactionId, committed: Option<u64>, cx: &mut App) {
        if let Some(frame) = self.frame.as_mut()
            && let Some((source, update)) = frame.draft
            && source == id
        {
            if committed == Some(update) {
                frame.draft = None;
            } else {
                self.replace_frame(None, cx);
            }
        }
    }

    fn replace_frame(&mut self, frame: Option<PreviewFrame>, cx: &mut App) {
        if let Some(previous) = std::mem::replace(&mut self.frame, frame) {
            cx.drop_image(previous.overlay, None);
            if let Some(image) = previous.overview
                && !self.overview().is_some_and(|next| Arc::ptr_eq(next, &image))
            {
                cx.drop_image(image, None);
            }
        }
    }

    fn request(&mut self, next: Option<Request>, cx: &mut App) {
        if !next.zip(self.requested).is_some_and(|(a, b)| a.same_samples(b)) {
            self.tones = None;
        }
        self.requested = next;
        if let Some(current) = &self.frame
            && !next.is_some_and(|req| req.can_display(current.request))
        {
            self.replace_frame(None, cx);
        }
    }

    fn publish(&mut self, frame: PreviewFrame, tones: Option<Tones>, cx: &mut Context<Viewport>) {
        let Some(next) = self.requested else { return };
        // A zone change invalidates the hatch but can reuse the worker's samples.
        // A zoom can reproject the frame but needs new samples.
        if next.same_samples(frame.request) {
            self.tones = tones;
        }
        if next.can_display(frame.request) {
            self.replace_frame(Some(frame), cx);
            cx.notify();
        }
    }
}

impl Viewport {
    // A completed frame covers the source rectangle of its own camera. Reproject
    // that rectangle while the worker catches up, even across several scroll events.
    pub(super) fn jpeg_overlay(&self, bounds: Bounds<Pixels>) -> Option<(Bounds<Pixels>, Arc<RenderImage>)> {
        let current = self.jpeg_preview.frame.as_ref()?;
        let frame = current.request;
        let camera = self.view_state().camera;
        let ratio = camera.zoom / frame.camera.zoom;
        let origin = |axis: usize| {
            self.window_length(frame.camera.center[axis] - camera.center[axis])
                - px(frame.extent[axis] as f32 * 0.5 * ratio / self.scale)
        };
        let dimensions = frame.extent.map(|v| px(v as f32 * ratio / self.scale));
        let target = Bounds::new(bounds.center() + point(origin(0), origin(1)), size(dimensions[0], dimensions[1]));
        Some((target, current.overlay.clone()))
    }

    pub(super) fn refresh_jpeg_preview(
        &mut self,
        levels: Levels,
        zones: Zones,
        clipping: bool,
        cx: &mut Context<Self>,
    ) {
        let view = self.view_state();
        let preview = self.gradient_overlay_visible();
        let adjust = self.shown_adjustments();
        let layers = adjust.gradient_layers;
        let mask = adjust.gradient_mask.filter(|m| preview || m.has_edits() || layers.has_edits());
        let request = self
            .jpeg
            .as_ref()
            .filter(|_| {
                (mask.is_some() || clipping || zones.bits() != 0 || levels != Levels::default())
                    && !view.extent.contains(&0)
            })
            .map(|jpeg| Request {
                mask,
                layers,
                preview,
                levels,
                grayscale: self.jpeg_grayscale(),
                clipping,
                photo: jpeg.image.id,
                camera: view.camera,
                extent: view.extent,
                zones,
            });
        if self.jpeg_preview.requested == request && !self.obsolete(self.jpeg_preview.latest) {
            return;
        }
        self.jpeg_preview.latest = if request.is_some() {
            let Ok(id) = self.editor.transition(|s| s.request(DESKTOP, Work::Preview)) else {
                log::warn!("preview queue full");
                return;
            };
            Some(id)
        } else {
            if let Some(id) = self.jpeg_preview.latest {
                let _ = self.editor.transition(|s| s.cancel_operation(DESKTOP, id));
            }
            None
        };
        self.jpeg_preview.request(request, cx);
        if self.jpeg_preview.task.is_none() {
            self.start_jpeg_preview(cx);
        }
    }

    fn start_jpeg_preview(&mut self, cx: &mut Context<Self>) {
        let (Some(request), Some(jpeg)) = (self.jpeg_preview.requested, &self.jpeg) else {
            return;
        };
        let Some(id) = self.jpeg_preview.latest else { return };
        let Some(job) = self.editor.transition(|s| s.dispatch(id)) else {
            return;
        };
        let source = jpeg.image.clone();
        let size = jpeg.size;
        let mut tones = self.jpeg_preview.tones.take();
        let mips = self.jpeg_preview.mips.clone();
        let cached_overview = self
            .jpeg_preview
            .frame
            .as_ref()
            .filter(|frame| {
                frame.request.mask == request.mask
                    && frame.request.layers == request.layers
                    && frame.request.levels == request.levels
                    && frame.request.clipping == request.clipping
            })
            .and_then(|frame| frame.overview.clone());
        let worker = cx.background_executor().spawn(async move {
            let bytes = source.as_bytes(0).expect("JPEG frame");
            let wrap = |pixels| Arc::new(RenderImage::new([Frame::new(pixels)]));
            let pixels = request.render(bytes, size, &mut tones, &mips);
            let overview = cached_overview.or_else(|| {
                (request.mask.is_some() || request.levels != Levels::default())
                    .then(|| wrap(mips.overview(bytes, size, request)))
            });
            (PreviewFrame { draft: job.input.draft, request, overlay: wrap(pixels), overview }, tones)
        });
        self.jpeg_preview.task = Some(cx.spawn(async move |this, cx| {
            let (frame, tones) = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.jpeg_preview.task = None;
                let accepted = matches!(
                    this.editor.transition(|s| s.complete(job.attempt, Completion::Derived)),
                    Some(Outcome::Succeeded { .. })
                );
                if accepted || this.editor.session().intermediate(job.attempt, this.jpeg_preview.latest) {
                    this.jpeg_preview.publish(frame, tones, cx);
                } else if this.jpeg_preview.requested.is_some_and(|next| next.same_samples(request)) {
                    // Sampling is independent of the curve. Reuse it without displaying stale pixels.
                    this.jpeg_preview.tones = tones;
                }
                if this.jpeg_preview.latest != Some(id) {
                    this.start_jpeg_preview(cx);
                }
            });
        }));
    }
}

impl Request {
    fn needs_tones(self) -> bool {
        self.mask.is_some() || self.clipping || self.levels != Levels::default()
    }

    fn same_adjusted_source(self, other: Self) -> bool {
        self.needs_tones() && other.needs_tones() && self.photo == other.photo && self.grayscale == other.grayscale
    }

    // Preserve an intermediate result while zooming or dragging, but never
    // display an obsolete zone selection or reproject a stripe-only overlay.
    fn can_display(self, other: Self) -> bool {
        self == other
            || (self.same_adjusted_source(other)
                && self.preview == other.preview
                && self.mask.is_some() == other.mask.is_some()
                && self.zones == other.zones
                && self.clipping == other.clipping
                && (self.levels == Levels::default()) == (other.levels == Levels::default()))
    }

    // The LUT and hatch are applied after sampling, so neither changes this cache.
    fn same_samples(self, other: Self) -> bool {
        self.same_adjusted_source(other) && self.camera == other.camera && self.extent == other.extent
    }
}

/// A separate raster for the requesting client. Never sample the desktop frame.
pub(super) fn client_preview(
    source: &RenderImage,
    size: [u32; 2],
    view: super::ViewState,
    document: crate::editor::Document,
) -> image::RgbaImage {
    let bytes = source.as_bytes(0).expect("decoded JPEG");
    if view.show_original {
        let [w, h] = size;
        let photo = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(w, h, bytes).expect("decoded JPEG");
        let [width, height] = view.extent;
        return image::RgbaImage::from_fn(width, height, |x, y| {
            let at = |i: u32, axis: usize| {
                view.camera.center[axis] + (i as f32 + 0.5 - view.extent[axis] as f32 * 0.5) / view.camera.zoom
            };
            let (x, y) = (at(x, 0), at(y, 1));
            if !(0.0..w as f32).contains(&x) || !(0.0..h as f32).contains(&y) {
                return image::Rgba([0; 4]);
            }
            let mut pixel = image::imageops::sample_bilinear(&photo, x / w as f32, y / h as f32).unwrap();
            pixel.0.swap(0, 2);
            pixel
        });
    }
    Request {
        mask: document.mask.filter(|m| m.has_edits() || document.layers.has_edits()),
        layers: document.layers,
        preview: false,
        levels: document.levels,
        grayscale: true,
        clipping: false,
        photo: source.id,
        camera: view.camera,
        extent: view.extent,
        zones: Default::default(),
    }
    .raster(bytes, size, &mut None, &Mips::default(), true)
}
