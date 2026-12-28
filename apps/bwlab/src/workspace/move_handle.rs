//! The move handle: a Luma button, customized here, that drags a floating piece and moves it with
//! the arrow keys.
use gpui::{
    Context, CursorStyle, DragMoveEvent, Empty, KeyDownEvent, MouseButton, MouseDownEvent, SharedString, WeakEntity,
    point, prelude::*, px,
};
use lucide_svg_static::Icon;
use opencr_core::theme::LookExt;
use xgpui_luma::controls::button::Button;
use xgpui_luma::infra::icon::lucide_icon;
use xgpui_luma::prelude::HasPresenter;
use xgpui_luma_look_radix::Look;

use opencr_core::tools::ButtonFlag as Flag;
use super::controls::icon_button;
use super::{TOP_BAR, Workspace};
use crate::layout::PanelId;

/// How far an arrow key moves what the handle holds.
pub(super) const NUDGE: f32 = 16.0;

/// Both grips accept arrow keys. Panel drags are bound by the SDK ListBox.
#[derive(Clone, Copy)]
pub(super) enum Movable {
    Panel(PanelId),
    Toolbar,
}

/// A handle for `target`, `width` wide, that does nothing while `held`.
pub(super) fn move_handle(
    id: impl Into<SharedString>,
    target: Movable,
    width: f32,
    held: Flag,
    look: &std::sync::Arc<Look>,
    cx: &mut Context<Workspace>,
) -> gpui::Entity<Button> {
    let workspace: WeakEntity<Workspace> = cx.weak_entity();
    let colors = look.clone();
    icon_button(id, Icon::GripVertical, look)
        .content(move |model, _| lucide_icon(Icon::GripVertical, colors.chrome().muted_text, model.icon_size()))
        .with_template_modifier(move |root, _| {
            let (press, nudge) = (workspace.clone(), workspace.clone());
            root.w(px(width))
                .min_w(px(width))
                .px_0()
                // Capture: the button's own press handler stops the event from going further.
                .capture_any_mouse_down(move |event: &MouseDownEvent, _, cx| {
                    if event.button == MouseButton::Left && matches!(target, Movable::Toolbar) {
                        let _ = press.update(cx, |this, cx| {
                            let [x, y] = this.toolbar_position(cx);
                            this.grab = event.position - point(px(x), px(y + TOP_BAR));
                        });
                    }
                })
                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                    let delta = match event.keystroke.key.as_str() {
                        "left" => [-NUDGE, 0.0],
                        "right" => [NUDGE, 0.0],
                        "up" => [0.0, -NUDGE],
                        "down" => [0.0, NUDGE],
                        _ => return,
                    };
                    let _ = nudge.update(cx, |this, cx| this.nudge(target, delta, cx));
                    cx.stop_propagation();
                })
                .when(!held.get(), |root| {
                    root.cursor(CursorStyle::OpenHand).when(matches!(target, Movable::Toolbar), |root| {
                        root.on_drag(target, |_, _, _, cx| cx.new(|_| Empty))
                    })
                })
        })
        .spawn(cx)
}

impl Workspace {
    /// The corner of `target` in the work area.
    fn corner(&self, target: Movable, cx: &Context<Self>) -> Option<[f32; 2]> {
        match target {
            Movable::Panel(id) => self.layout.rect(id, self.area).map(|rect| [rect.x, rect.y]),
            Movable::Toolbar => Some(self.toolbar_position(cx)),
        }
    }

    fn move_to(&mut self, target: Movable, position: [f32; 2], cx: &mut Context<Self>) {
        let area = self.area;
        self.change(cx, |layout| match target {
            Movable::Panel(id) => layout.move_to(id, position, area),
            Movable::Toolbar => layout.move_toolbar(position, super::toolbar::SIZE, area),
        });
    }

    fn nudge(&mut self, target: Movable, [dx, dy]: [f32; 2], cx: &mut Context<Self>) {
        let held = match target {
            Movable::Panel(id) => self.layout.panel(id).pinned,
            Movable::Toolbar => self.layout.all_pinned(),
        };
        if let Some([x, y]) = self.corner(target, cx).filter(|_| !held) {
            self.move_to(target, [x + dx, y + dy], cx);
        }
    }

    pub(super) fn drag(&mut self, event: &DragMoveEvent<Movable>, cx: &mut Context<Self>) {
        let target = *event.drag(cx);
        let corner = event.event.position - event.bounds.origin - self.grab;
        self.move_to(target, [corner.x.as_f32(), corner.y.as_f32()], cx);
    }
}
