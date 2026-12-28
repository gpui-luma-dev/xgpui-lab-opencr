//! Wipe between two grades of the same photo. Keep position relative to the visible
//! portion of the photo so zooming cannot strand the handle outside the window.
use gpui::{Bounds, ContentMask, Context, Entity, IntoElement, Pixels, Window, div, prelude::*, px};
use xgpui_luma::controls::dock_splitter::{DockSplitter, SplitterOrientation};
use xgpui_luma_look_radix as radix;

use super::{Viewport, jpeg::Jpeg};
use crate::engine::gpu::Split;
use SplitterOrientation::{Horizontal, Vertical};

pub(super) struct Comparison {
    axis: SplitterOrientation,
    fraction: f32,
    start: f32,
    handle: Entity<DockSplitter>,
}

#[derive(Clone, Copy)]
pub(super) struct Divider {
    axis: SplitterOrientation,
    photo: Bounds<Pixels>,
    position: Pixels,
}

impl Divider {
    fn span(self) -> f32 {
        match self.axis {
            Vertical => self.photo.size.width,
            Horizontal => self.photo.size.height,
        }
        .as_f32()
    }

    pub fn physical(self, scale: f32) -> Split {
        let cut = (self.position.as_f32() * scale).round() as u32;
        match self.axis {
            Vertical => Split::Vertical(cut),
            Horizontal => Split::Horizontal(cut),
        }
    }

    fn clips(self, bounds: Bounds<Pixels>) -> [Bounds<Pixels>; 2] {
        let mut original = bounds;
        let mut current = bounds;
        match self.axis {
            Vertical => {
                original.size.width = self.position;
                current.origin.x += self.position;
                current.size.width -= self.position;
            }
            Horizontal => {
                original.size.height = self.position;
                current.origin.y += self.position;
                current.size.height -= self.position;
            }
        }
        [original, current]
    }
}

impl Viewport {
    pub fn toggle_compare(&mut self, axis: SplitterOrientation, cx: &mut Context<Self>) -> bool {
        if self.compare.as_ref().is_some_and(|c| c.axis == axis) {
            self.compare = None;
        } else if self.has_image() {
            let handle = radix::dock_splitter_builder(&self.look, "image-compare", axis)
                .template(radix::dock_splitter_template(true))
                .aria_label("Original and current image")
                .keyboard_step(px(8.0))
                .with_template_modifier(|root, _| {
                    root.debug_selector(|| "compare-divider".into()).bg(gpui::white()).shadow_sm()
                })
                .on_resize_started(cx, |this: &mut Self, _| {
                    if let Some(c) = &mut this.compare {
                        c.start = c.fraction;
                    }
                })
                .on_resized(cx, |this: &mut Self, delta, cx| {
                    let Some(divider) = this.divider() else { return };
                    if let Some(c) = &mut this.compare {
                        c.fraction = (c.start + delta / divider.span()).clamp(0.0, 1.0);
                        if this.jpeg.is_none() {
                            this.render_frame(cx);
                        }
                        cx.notify();
                    }
                })
                .spawn(cx);
            self.compare = Some(Comparison { axis, fraction: 0.5, start: 0.5, handle });
        }
        self.render_frame(cx);
        cx.notify();
        self.compare.is_some()
    }

    pub(super) fn divider(&self) -> Option<Divider> {
        let compare = self.compare.as_ref()?;
        let origin = self.window_point([0.0, 0.0])?;
        let end = self.window_point([1.0, 1.0])?;
        let mut photo = Bounds::from_corners(origin, end).intersect(&self.bounds);
        photo.origin -= self.bounds.origin;
        if photo.size.width <= px(0.0) || photo.size.height <= px(0.0) {
            return None;
        }
        let position = match compare.axis {
            Vertical => photo.left() + photo.size.width * compare.fraction,
            Horizontal => photo.top() + photo.size.height * compare.fraction,
        };
        Some(Divider { axis: compare.axis, photo, position })
    }

    pub(super) fn compare_handle(&self) -> Option<impl IntoElement + use<>> {
        let divider = self.divider()?;
        let handle = self.compare.as_ref()?.handle.clone();
        let container = div().absolute().flex();
        let line = match divider.axis {
            Vertical => {
                container.left(divider.position - px(0.5)).top(divider.photo.top()).h(divider.photo.size.height)
            }
            Horizontal => container
                .flex_col()
                .top(divider.position - px(0.5))
                .left(divider.photo.left())
                .w(divider.photo.size.width),
        };
        Some(line.child(handle))
    }

    pub(super) fn paint_jpeg(&self, jpeg: &Jpeg, bounds: Bounds<Pixels>, window: &mut Window) {
        let image =
            Bounds::from_corners(self.window_point([0.0, 0.0]).unwrap(), self.window_point([1.0, 1.0]).unwrap());
        // Clip at compositing time to preserve identical sampling coordinates on both sides.
        let paint = |window: &mut Window, current: bool| {
            let overview = self.jpeg_preview.overview.as_ref().filter(|_| current);
            if let Err(error) = window.paint_image(
                bounds,
                image,
                Default::default(),
                overview.unwrap_or(&jpeg.image).clone(),
                0,
                current && overview.is_none() && self.jpeg_grayscale(),
            ) {
                log::error!("painting JPEG: {error:#}");
            }
            if current
                && let Some((target, mask)) = self.jpeg_overlay(bounds)
                && let Err(error) =
                    window.paint_image(bounds.intersect(&image), target, Default::default(), mask, 0, false)
            {
                log::error!("painting JPEG preview: {error:#}");
            }
        };
        if let Some(divider) = self.divider() {
            let [before, after] = divider.clips(bounds);
            window.with_content_mask(Some(ContentMask { bounds: before }), |window| paint(window, false));
            window.with_content_mask(Some(ContentMask { bounds: after }), |window| paint(window, true));
        } else {
            paint(window, true);
        }
    }
}
