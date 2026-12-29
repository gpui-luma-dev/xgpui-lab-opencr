//! Transient editing state stays separate from the photo's gradient mask.
use std::time::Duration;
use crate::engine::levels::BasicAdjustments;
use super::*;
use crate::editor::{ContextId, Edit, Snapshot, Target};
use crate::engine::gradient::{GradientMask, Shape, Ellipse};

const DESKTOP: ContextId = ContextId(0);

const OVERLAY_DELAY: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(super) struct Editor {
    overlay: bool,
    /// A pending restore temporarily suppresses the user's overlay choice.
    restore: Option<Task<()>>,
    drag: Option<Drag>,
}

enum Drag {
    Handle(usize),
    Draw([f32; 2]),
}

impl Viewport {
    pub fn editing_gradient(&self) -> bool {
        self.targets_gradient() && !self.show_original
    }

    pub fn targets_gradient(&self) -> bool {
        self.editor_snapshot().target == Target::Gradient
    }

    pub fn edit_gradient(&mut self, active: bool, cx: &mut Context<Self>) {
        let target = if active { Target::Gradient } else { Target::Photo };
        if self.editor_snapshot().target != target || (!active && self.gradient.overlay) {
            if self.editor.select(DESKTOP, target).is_err() {
                return;
            }
            self.drag = None;
            self.gradient = Editor { overlay: active, ..Default::default() };
            self.render_frame(cx);
            cx.notify();
        }
    }

    /// The overlay is display-only and can be toggled independently of the handles.
    pub fn gradient_overlay_visible(&self) -> bool {
        self.gradient.overlay
            && self.gradient.restore.is_none()
            && self.adjust.gradient_mask.is_some()
            && !self.show_original
    }

    /// Each adjustment replaces the timer. Dropping the editor cancels it too.
    pub(super) fn pause_gradient_overlay(&mut self, cx: &mut Context<Self>) {
        if !self.gradient.overlay {
            return;
        }
        if !self.editing_gradient() {
            self.gradient.overlay = false;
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
        if self.adjust.gradient_mask.is_some() && (self.gradient.overlay != visible || self.gradient.restore.is_some())
        {
            self.gradient.restore = None;
            self.gradient.overlay = visible;
            self.render_frame(cx);
            cx.notify();
        }
    }

    pub fn editor_snapshot(&self) -> Snapshot {
        self.editor.snapshot(DESKTOP)
    }

    pub fn active_basic(&self) -> BasicAdjustments {
        self.editor_snapshot().basic()
    }

    pub fn edit_basic(&mut self, edit: Edit, cx: &mut Context<Self>) {
        if !self.has_image() {
            return;
        }
        let before = self.editor_snapshot();
        let Ok(after) = self.editor.apply(DESKTOP, before.command(edit)) else {
            return;
        };
        if after.revision != before.revision {
            match after.target {
                Target::Photo => self.levels_changed(cx),
                Target::Gradient => self.set_gradient_mask(after.mask, cx),
            }
        }
    }

    pub fn set_gradient_mask(&mut self, mask: Option<GradientMask>, cx: &mut Context<Self>) {
        if !self.has_image() {
            return;
        }
        if mask.is_none() {
            self.gradient = Editor::default();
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

    pub(super) fn press_gradient(&mut self, position: Point<Pixels>) {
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
    }

    pub(super) fn move_gradient(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.gradient.drag = None;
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
        self.set_gradient_mask(Some(mask), cx);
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
