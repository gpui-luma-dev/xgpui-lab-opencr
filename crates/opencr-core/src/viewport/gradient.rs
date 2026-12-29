//! Transient editing state stays separate from the photo's linear mask.
use super::*;
use crate::engine::gradient::LinearMask;

#[derive(Default)]
pub(super) struct Editor {
    active: bool,
    overlay: bool,
    drag: Option<Drag>,
}

enum Drag {
    Full,
    Clear,
    Draw([f32; 2]),
}

impl Viewport {
    pub fn editing_gradient(&self) -> bool {
        self.gradient.active && self.adjust.linear_mask.is_some() && !self.show_original
    }

    pub fn edit_gradient(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.gradient.active != active || (!active && self.gradient.overlay) {
            self.gradient = Editor { active, overlay: active, drag: None };
            self.render_frame(cx);
            cx.notify();
        }
    }

    /// The overlay is display-only and can be toggled independently of the handles.
    pub fn gradient_overlay_visible(&self) -> bool {
        self.gradient.overlay && self.adjust.linear_mask.is_some() && !self.show_original
    }

    pub fn set_gradient_overlay(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.gradient.overlay != visible && self.adjust.linear_mask.is_some() {
            self.gradient.overlay = visible;
            self.render_frame(cx);
            cx.notify();
        }
    }

    pub fn set_linear_mask(&mut self, mask: Option<LinearMask>, cx: &mut Context<Self>) {
        if !self.has_image() {
            return;
        }
        if mask.is_none() {
            self.gradient = Editor::default();
        }
        self.set_adjustments(Adjustments { linear_mask: mask, ..self.adjust }, cx);
    }

    fn handles(&self) -> Option<[Point<Pixels>; 2]> {
        let mask = self.adjust.linear_mask?;
        Some([self.window_point(mask.full)?, self.window_point(mask.clear)?])
    }

    pub(super) fn press_gradient(&mut self, position: Point<Pixels>) {
        let Some([full, clear]) = self.handles() else { return };
        let near = |p: Point<Pixels>| (p.x - position.x).as_f32().hypot((p.y - position.y).as_f32()) <= 10.;
        self.gradient.drag = if near(full) {
            Some(Drag::Full)
        } else if near(clear) {
            Some(Drag::Clear)
        } else {
            self.photo_point(position).filter(|p| p.iter().all(|v| (0.0..=1.).contains(v))).map(Drag::Draw)
        };
    }

    pub(super) fn move_gradient(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.gradient.drag = None;
            return;
        }
        let (Some(drag), Some(mut mask), Some(p)) =
            (&self.gradient.drag, self.adjust.linear_mask, self.photo_point(event.position))
        else {
            return;
        };
        let p = p.map(|v| v.clamp(0., 1.));
        match drag {
            Drag::Full => mask.full = p,
            Drag::Clear => mask.clear = p,
            Drag::Draw(start) => {
                mask.full = *start;
                mask.clear = p;
            }
        }
        let (Some(a), Some(b)) = (self.window_point(mask.full), self.window_point(mask.clear)) else {
            return;
        };
        if (a.x - b.x).as_f32().hypot((a.y - b.y).as_f32()) >= 4. {
            self.set_linear_mask(Some(mask), cx);
        }
    }

    pub(super) fn end_gradient_drag(&mut self) {
        self.gradient.drag = None;
    }

    pub(super) fn paint_gradient(&self, window: &mut Window) {
        if !self.editing_gradient() {
            return;
        }
        let Some([full, clear]) = self.handles() else { return };
        let white = gpui::white();
        let black = gpui::black();
        for (width, color) in [(3., black.opacity(0.65)), (1., white)] {
            let mut path = gpui::PathBuilder::stroke(px(width));
            path.move_to(full);
            path.line_to(clear);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
        for (p, fill, border) in [(full, white, black), (clear, black, white)] {
            let rect = Bounds::new(p - point(px(6.), px(6.)), gpui::size(px(12.), px(12.)));
            window.paint_quad(gpui::quad(rect, px(6.), fill, px(2.), border, gpui::BorderStyle::Solid));
        }
    }
}
