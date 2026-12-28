//! A panel: a header that drags, docks, pins, collapses and closes it, over its body.
use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px};
use opencr_core::theme::LookExt;
use xgpui_luma::theme::LumaChrome;

use super::move_handle::{Movable, draggable};
use super::{Workspace, style};
use crate::layout::{HEADER, PanelId, Place, Rect, Side};

impl Workspace {
    pub(super) fn drop_side(&self, window: &Window) -> Option<Side> {
        let pointer = window.mouse_position();
        Side::at([pointer.x.as_f32(), pointer.y.as_f32() - super::TOP_BAR], self.area)
    }

    /// Show the final slot without moving the other panels until release.
    pub(super) fn dock_preview(&self, window: &Window) -> Option<AnyElement> {
        let id = self.dragging_panel?;
        let side = self.drop_side(window)?;
        let mut preview = self.layout.clone();
        preview.dock(id, side);
        let rect = preview.rect(id, self.area)?;
        let accent = self.look.resolve_role(xgpui_luma_look_radix::SemanticRole::Focus).hsla();
        let chrome = self.look.chrome();
        Some(
            div()
                .debug_selector(|| "dock-preview".into())
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .rounded(px(style::RADIUS))
                .border_1()
                .border_color(accent)
                .bg(accent.opacity(0.10))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .rounded(px(style::RADIUS))
                        .px(px(10.0))
                        .py(px(4.0))
                        .bg(chrome.panel_background)
                        .text_color(chrome.body_text)
                        .child(match side {
                            Side::Left => "Dock left",
                            Side::Right => "Dock right",
                        }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn panel(&self, id: PanelId, rect: Rect, cx: &mut Context<Self>) -> AnyElement {
        let chrome = self.look.chrome();
        let key = id.key();
        let panel = self.layout.panel(id);
        style::card(&chrome)
            .id(key)
            .debug_selector(move || format!("panel-{key}"))
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(matches!(panel.place, Place::Float { .. }), |card| card.shadow_md())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.change(cx, |layout| layout.raise(id))),
            )
            .child(self.panel_header(id, cx))
            .when(!panel.collapsed, |card| card.child(panel_body(id, &chrome)))
            .into_any_element()
    }

    fn panel_header(&self, id: PanelId, cx: &mut Context<Self>) -> impl IntoElement {
        let controls = self.controls.panel(id);
        let key = id.key();
        // The title drags the panel too, as a window's title bar would.
        let title = div()
            .id(SharedString::from(format!("{key}-handle")))
            .debug_selector(move || format!("{key}-handle"))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(id.title())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.hold(Movable::Panel(id), event.position, cx)
                }),
            )
            .when(!self.layout.panel(id).pinned, |title| draggable(title.cursor_grab(), Movable::Panel(id)));
        div()
            .flex_none()
            .h(px(HEADER))
            .px(px(4.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .child(controls.grip.clone())
            .child(title)
            .child(controls.menu.clone())
            .child(controls.pin.clone())
            .child(controls.collapse.clone())
            .child(controls.close.clone())
    }
}

/// A placeholder until the panel has controls.
fn panel_body(id: PanelId, chrome: &LumaChrome) -> impl IntoElement {
    div()
        .flex_1()
        .min_h_0()
        .p(px(12.0))
        .border_t_1()
        .border_color(chrome.border)
        .child(div().text_color(chrome.muted_text).child(format!("{} will go here.", id.title())))
}
