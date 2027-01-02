//! A panel: a header that drags, docks, pins, collapses and closes it, over its body.
use std::{rc::Rc, cell::Cell};
use gpui::{
    StyledImage, AnyElement, Context, MouseButton, MouseDownEvent, SharedString, Point, Pixels, div, prelude::*, px,
};
use opencr_core::theme::LookExt;
use xgpui_luma::theme::LumaChrome;

use super::hosts::PanelDrag;
use xgpui_luma::infra::drag_drop::bind_drag_source;
use super::{Workspace, style};
use crate::layout::{HEADER, PanelId, Place, Rect};

impl Workspace {
    pub(super) fn panel(&self, id: PanelId, rect: Rect, cx: &mut Context<Self>) -> AnyElement {
        let chrome = self.look.chrome();
        let key = id.key();
        let panel = self.layout.panel(id);
        // Measure the scrolled header rather than using the unscrolled row position.
        let origin = Rc::new(Cell::new(Point::default()));
        let measured = origin.clone();
        style::panel_surface(&chrome)
            .when(self.dragging_panel != Some(id), |card| match panel.place {
                Place::Docked(_) => card.block_mouse_except_scroll(),
                Place::Float { .. } => card.occlude(),
            })
            .on_children_prepainted(move |children, _, _| {
                if let Some(header) = children.first() {
                    measured.set(header.origin - gpui::point(px(1.0), px(1.0)));
                }
            })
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
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.change(cx, |layout| layout.raise(id))),
            )
            .child(self.panel_header(id, origin, cx))
            .when(!panel.collapsed, |card| card.child(self.panel_body(id, &chrome, cx)))
            .into_any_element()
    }

    fn panel_header(&self, id: PanelId, origin: Rc<Cell<Point<Pixels>>>, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(if id == PanelId::Adjustments && self.viewport.read(cx).targets_gradient() {
                "Mask adjustments".into()
            } else {
                id.title()
            });
        let mut handle = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(2.0))
            .child(controls.grip.clone())
            .child(title);
        if !self.layout.panel(id).pinned && self.dragging_panel.is_none() {
            let source = div()
                .id(SharedString::from(format!("{}-source", id.key())))
                .absolute()
                .inset_0()
                .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, _| {
                    if event.button == MouseButton::Left {
                        this.grab = event.position - origin.get();
                    }
                }));
            let side = match self.layout.panel(id).place {
                Place::Docked(side) => Some(side),
                Place::Float { .. } => None,
            };
            let drag = PanelDrag::new(cx.entity_id(), side, vec![id]).unwrap();
            handle = handle.child(bind_drag_source(
                source.cursor_grab(),
                drag,
                |_, _, _, cx| cx.new(|_| gpui::Empty),
                cx,
                Workspace::panel_drag_event,
            ));
        }
        div()
            .flex_none()
            .h(px(HEADER))
            .px(px(4.0))
            .flex()
            .items_center()
            .gap(px(2.0))
            .child(handle)
            .when(id == PanelId::Levels, |header| header.child(self.controls.reset_levels.clone()))
            .child(controls.menu.clone())
            .child(controls.pin.clone())
            .child(controls.collapse.clone())
            .child(controls.close.clone())
    }

    fn panel_body(&self, id: PanelId, chrome: &LumaChrome, cx: &Context<Self>) -> impl IntoElement {
        let body = div().flex_1().min_h_0().p(px(12.0));
        match id {
            PanelId::Masks => body.child(self.masks.view(chrome, &self.look, self.viewport.read(cx))),
            PanelId::Adjustments => body.child(self.basic.view(chrome, self.viewport.read(cx).active_basic())),
            PanelId::Levels => body.child(self.levels.view(chrome, cx)),
            PanelId::Histogram => {
                let counts = self.viewport.read(cx).histogram().cloned();
                body.child(opencr_core::histogram_view::inline_histogram(&self.look, counts))
            }
            PanelId::ZoneSystem => {
                body.child(self.zones.read(cx).view(&self.look, self.viewport.read(cx).histogram().cloned()))
            }
            PanelId::OriginalImage => {
                body.overflow_hidden().children(self.viewport.read(cx).original_thumbnail().map(|image| {
                    gpui::img(image)
                        .debug_selector(|| "original-thumbnail".into())
                        .size_full()
                        .object_fit(gpui::ObjectFit::Contain)
                }))
            }
            PanelId::Blank(_) => body,
            _ => body
                .border_t_1()
                .border_color(chrome.border)
                .child(div().text_color(chrome.muted_text).child(format!("{} will go here.", id.title()))),
        }
    }
}
