//! The presets button along the bottom, and the tray it opens above itself.
use gpui::{AnyElement, div, prelude::*, px};
use opencr_core::theme::LookExt;
use xgpui_luma::theme::LumaChrome;

use super::{Workspace, style};
use crate::layout::{EDGE, HEADER, LEFT_COLUMN, PRESETS_BAR, RIGHT_COLUMN, TRAY};

impl Workspace {
    pub(super) fn presets_bar(&self) -> AnyElement {
        div()
            .absolute()
            .left(px(LEFT_COLUMN))
            .right(px(RIGHT_COLUMN))
            .bottom_0()
            .h(px(PRESETS_BAR))
            .flex()
            .items_center()
            .justify_center()
            .child(self.controls.presets.clone())
            .into_any_element()
    }

    pub(super) fn tray(&self) -> AnyElement {
        let chrome = self.look.chrome();
        let header = div()
            .flex_none()
            .h(px(HEADER))
            .px(px(8.0))
            .flex()
            .items_center()
            .child(div().flex_1().font_weight(gpui::FontWeight::SEMIBOLD).child("Presets"))
            .child(self.controls.close_presets.clone());
        let row = div()
            .id("presets-row")
            .flex()
            .gap(px(8.0))
            .px(px(8.0))
            .overflow_x_scroll()
            .children(self.presets.iter().map(|name| preset_tile(name.clone(), &chrome)));
        // As wide as its presets, up to the space between the columns; then the row scrolls.
        let card = style::card(&chrome)
            .debug_selector(|| "presets-tray".into())
            .max_w_full()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(row);
        div()
            .absolute()
            .left(px(LEFT_COLUMN + EDGE))
            .right(px(RIGHT_COLUMN + EDGE))
            .bottom(px(PRESETS_BAR))
            .h(px(TRAY))
            .flex()
            .justify_center()
            .child(card)
            .into_any_element()
    }
}

fn preset_tile(name: impl IntoElement, chrome: &LumaChrome) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(96.0))
        .h(px(84.0))
        .flex()
        .items_end()
        .justify_center()
        .pb(px(6.0))
        .rounded(px(style::RADIUS))
        .border_1()
        .border_color(chrome.border)
        .text_size(px(11.0))
        .text_color(chrome.muted_text)
        .child(name)
}
