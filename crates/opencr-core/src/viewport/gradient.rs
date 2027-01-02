//! Transient editing state stays separate from the photo's gradient mask.
use std::time::Duration;
use super::editing::DESKTOP;
use super::*;
use crate::editor::{InputRoute, MaskEdit, Target, Tool, Update};
use crate::engine::gradient::{GradientMask, Shape, Ellipse};

/// Sample the same coverage as the photo overlay, independent of tone edits.
pub fn gradient_thumbnail(shape: Shape, inverted: bool, size: [u32; 2]) -> Arc<gpui::RenderImage> {
    let mask = GradientMask { shape, inverted, ..Default::default() };
    let ramp = crate::engine::gradient::Ramp::new(Some(mask), size);
    let [w, h] = size.map(|n| n as f32);
    let scale = 96. / w.max(h).max(1.);
    let pixels =
        image::RgbaImage::from_fn((w * scale).round().max(1.) as u32, (h * scale).round().max(1.) as u32, |x, y| {
            let weight = ramp.weight((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
            let gray = (weight * 255.).round() as u8;
            image::Rgba([gray, gray, gray, 255])
        });
    Arc::new(gpui::RenderImage::new([image::Frame::new(pixels)]))
}

const OVERLAY_DELAY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Editor {
    /// A pending restore temporarily suppresses the user's overlay choice.
    restore: Option<Task<()>>,
    drag: Option<Drag>,
}

enum Drag {
    Handle(usize),
    Draw([f32; 2]),
}

impl Viewport {
    pub fn with_initial_masks(mut self, masks: [Option<GradientMask>; crate::engine::gradient::MASK_SLOTS]) -> Self {
        self.initial_masks = masks;
        self.seed_masks();
        self
    }

    pub(super) fn seed_masks(&mut self) {
        self.editor.transition(|s| s.seed_masks(self.initial_masks));
        let doc = self.editor_snapshot().committed;
        self.adjust.gradient_mask = doc.mask;
        self.adjust.gradient_layers = doc.layers;
    }

    pub fn select_gradient(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.has_image() {
            return;
        }
        let before = self.editor_snapshot().committed;
        if self.desktop_transition(cx, |s| s.select_mask(DESKTOP, index)).is_err() {
            return;
        }
        self.gradient = Default::default();
        self.project_edit(before, editing::EditOrigin::External, cx);
        self.edit_gradient(true, cx);
        self.set_gradient_overlay(true, cx);
    }

    pub fn add_gradient(&mut self, shape: Shape, cx: &mut Context<Self>) {
        if !self.has_image() {
            return;
        }
        let before = self.editor_snapshot().committed;
        if self.desktop_transition(cx, |s| s.add_mask(DESKTOP, shape)).is_ok() {
            self.project_edit(before, editing::EditOrigin::Desktop, cx);
            self.edit_gradient(true, cx);
            self.set_gradient_overlay(true, cx);
        }
    }

    pub fn editing_gradient(&self) -> bool {
        self.gradient_active() && !self.view_state().show_original
    }

    pub fn gradient_active(&self) -> bool {
        self.editor_snapshot().active_tool == Some(Tool::Gradient)
    }

    pub(super) fn routes_gradient(&self) -> bool {
        self.editor_snapshot().input_route == InputRoute::Tool(Tool::Gradient) && !self.view_state().show_original
    }

    pub fn targets_gradient(&self) -> bool {
        self.editor_snapshot().target == Target::Gradient
    }

    pub fn edit_gradient(&mut self, active: bool, cx: &mut Context<Self>) {
        let target = if active { Target::Gradient } else { Target::Photo };
        let tool = active.then_some(Tool::Gradient);
        let state = self.editor_snapshot();
        if state.target != target || state.active_tool != tool || (!active && self.view_state().gradient_overlay) {
            if self
                .desktop_transition(cx, |s| {
                    s.select(DESKTOP, target)?;
                    s.activate(DESKTOP, tool)
                })
                .is_err()
            {
                return;
            }
            self.drag = None;
            self.gradient = Editor::default();
            self.update_view(|v| v.gradient_overlay = active);
            self.render_frame(cx);
            cx.notify();
        }
    }

    /// The overlay is display-only and can be toggled independently of the handles.
    pub fn gradient_overlay_visible(&self) -> bool {
        self.view_state().gradient_overlay
            && self.gradient.restore.is_none()
            && self.adjust.gradient_mask.is_some()
            && !self.view_state().show_original
    }

    /// Each adjustment replaces the timer. Dropping the editor cancels it too.
    pub(super) fn pause_gradient_overlay(&mut self, cx: &mut Context<Self>) {
        if !self.view_state().gradient_overlay {
            return;
        }
        if !self.editing_gradient() {
            self.update_view(|v| v.gradient_overlay = false);
            return;
        }
        let delay = cx.background_executor().timer(OVERLAY_DELAY);
        self.gradient.restore = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |this, cx| {
                this.gradient.restore = None;
                this.render_frame(cx);
                cx.notify();
            });
        }));
    }

    pub fn set_gradient_overlay(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.adjust.gradient_mask.is_some()
            && (self.view_state().gradient_overlay != visible || self.gradient.restore.is_some())
        {
            self.gradient.restore = None;
            self.update_view(|v| v.gradient_overlay = visible);
            self.render_frame(cx);
            cx.notify();
        }
    }

    pub fn set_gradient_mask(&mut self, mask: Option<GradientMask>, cx: &mut Context<Self>) {
        if !self.has_image() {
            return;
        }
        self.set_adjustments(Adjustments { gradient_mask: mask, ..self.adjust }, cx);
    }

    fn ellipse_axes(&self, e: Ellipse) -> [Point<Pixels>; 2] {
        let size = self.image.unwrap();
        let axes = e.axes();
        std::array::from_fn(|i| {
            let radius = self.window_length(size[i] as f32 * e.radii[i]);
            point(radius * axes[i][0], radius * axes[i][1])
        })
    }

    fn handles(&self) -> Option<Vec<Point<Pixels>>> {
        Some(match self.adjust.gradient_mask?.shape {
            Shape::Linear { full, clear } => vec![self.window_point(full)?, self.window_point(clear)?],
            Shape::Radial(e) => {
                let c = self.window_point(e.center)?;
                let [x, y] = self.ellipse_axes(e);
                vec![c, c + x, c - x, c + y, c - y]
            }
        })
    }

    pub(super) fn press_gradient(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(handles) = self.handles() else { return };
        let distance = |p: &Point<Pixels>| (p.x - position.x).as_f32().hypot((p.y - position.y).as_f32());
        self.gradient.drag = handles
            .iter()
            .enumerate()
            .filter(|(_, p)| distance(p) <= 10.)
            .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
            .map(|(i, _)| Drag::Handle(i))
            .or_else(|| {
                self.photo_point(position).filter(|p| p.iter().all(|v| (0.0..=1.).contains(v))).map(Drag::Draw)
            });
        if self.gradient.drag.is_some() {
            if self
                .desktop_transition(cx, |s| {
                    s.begin_active(DESKTOP, s.snapshot(DESKTOP).revision, Tool::Gradient, Target::Gradient)
                })
                .is_err()
            {
                self.gradient.drag = None;
            } else {
                cx.notify();
            }
        }
    }

    pub(super) fn move_gradient(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            if self.gradient.drag.is_some() {
                self.cancel_edit(cx);
            }
            return;
        }
        let (Some(drag), Some(mut mask), Some(p), Some(size)) =
            (&self.gradient.drag, self.adjust.gradient_mask, self.photo_point(event.position), self.image)
        else {
            return;
        };
        let clipped = p.map(|v| v.clamp(0., 1.));
        match &mut mask.shape {
            Shape::Linear { full, clear } => {
                match drag {
                    Drag::Handle(0) => *full = clipped,
                    Drag::Handle(_) => *clear = clipped,
                    Drag::Draw(start) => {
                        *full = *start;
                        *clear = clipped;
                    }
                }
                let (Some(a), Some(b)) = (self.window_point(*full), self.window_point(*clear)) else {
                    return;
                };
                if (a.x - b.x).as_f32().hypot((a.y - b.y).as_f32()) < 4. {
                    return;
                }
            }
            Shape::Radial(e) => {
                let [w, h] = size.map(|n| n as f32);
                match drag {
                    Drag::Handle(0) => e.center = clipped,
                    Drag::Handle(i) => {
                        let axis = if *i <= 2 { 0 } else { 1 };
                        let [dx, dy] = e.axes()[axis];
                        let radius = ((p[0] - e.center[0]) * w * dx + (p[1] - e.center[1]) * h * dy).abs();
                        if self.window_length(radius) < px(8.) {
                            return;
                        }
                        e.radii[axis] = radius / size[axis] as f32;
                    }
                    Drag::Draw(start) => {
                        let radii = [(p[0] - start[0]).abs(), (p[1] - start[1]).abs()];
                        if self.window_length((radii[0] * w).min(radii[1] * h)) < px(8.) {
                            return;
                        }
                        e.center = *start;
                        e.radii = radii;
                        e.angle = 0.;
                    }
                }
            }
        }
        self.update_edit(Tool::Gradient, Update::Gradient(MaskEdit::Shape(mask.shape)), cx);
    }

    pub(super) fn end_gradient_drag(&mut self) {
        self.gradient.drag = None;
    }

    pub(super) fn paint_gradient(&self, window: &mut Window) {
        if !self.editing_gradient() {
            return;
        }
        let Some(handles) = self.handles() else { return };
        let mask = self.adjust.gradient_mask.unwrap();
        let white = gpui::white();
        let black = gpui::black();
        for (width, color) in [(3., black.opacity(0.65)), (1., white)] {
            let mut path = gpui::PathBuilder::stroke(px(width));
            match mask.shape {
                Shape::Linear { .. } => {
                    path.move_to(handles[0]);
                    path.line_to(handles[1]);
                }
                Shape::Radial(e) => {
                    let [a, b] = self.ellipse_axes(e);
                    path.move_to(handles[1]);
                    for i in 1..128 {
                        let (s, c) = (std::f32::consts::TAU * i as f32 / 128.).sin_cos();
                        path.line_to(handles[0] + point(a.x * c + b.x * s, a.y * c + b.y * s));
                    }
                    path.close();
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
        for (i, p) in handles.into_iter().enumerate() {
            let (fill, border) = if (i == 0) != mask.inverted {
                (white, black)
            } else {
                (black, white)
            };
            let rect = Bounds::new(p - point(px(6.), px(6.)), gpui::size(px(12.), px(12.)));
            window.paint_quad(gpui::quad(rect, px(6.), fill, px(2.), border, gpui::BorderStyle::Solid));
        }
    }
}

#[test]
fn thumbnail_preserves_aspect_and_inverts_coverage() {
    let shape = Shape::Radial(Ellipse::default());
    let normal = gradient_thumbnail(shape, false, [1200, 800]);
    let inverted = gradient_thumbnail(shape, true, [1200, 800]);
    let pixels = normal.as_bytes(0).unwrap();
    assert_eq!(pixels.len(), 96 * 64 * 4);
    assert_eq!(pixels[0], 0);
    assert_eq!(pixels[(32 * 96 + 48) * 4], 255);
    for (a, b) in pixels.chunks_exact(4).zip(inverted.as_bytes(0).unwrap().chunks_exact(4)) {
        assert!((i32::from(a[0]) + i32::from(b[0]) - 255).abs() <= 1);
    }
}
