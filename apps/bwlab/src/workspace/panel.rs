//! A panel: a header that drags, docks, pins, collapses and closes it, over its body.
use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, SharedString, div, prelude::*, px};
use opencr_core::theme::LookExt;
use xgpui_luma::theme::LumaChrome;

use super::move_handle::{Movable, draggable};
use super::{Workspace, style};
use crate::layout::{HEADER, PanelId, Place, Rect};

impl Workspace {
    pub(super) fn panel(&self, id: PanelId, rect: Rect, cx: &mut Context<Self>) -> AnyElement {
        let chrome = self.look.chrome();
        let key = id.key();
        let panel = self.layout.panel(id);
        let radius = if matches!(panel.place, Place::Docked(_)) {
            0.0
        } else {
            style::RADIUS
        };
        style::card(&chrome)
            .id(SharedString::from(key.clone()))
            .debug_selector(move || format!("panel-{key}"))
            .absolute()
            .left(px(rect.x))
            .top(px(rect.y))
            .w(px(rect.width))
            .h(px(rect.height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(radius))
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
        .when(!matches!(id, PanelId::Blank(_)), |body| {
            body.child(div().text_color(chrome.muted_text).child(format!("{} will go here.", id.title())))
        })
}
