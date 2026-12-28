//! The image tools: a small card that starts under the photo and drags by its grip.
use gpui::{AnyElement, App, prelude::*, px};
use opencr_core::theme::LookExt;

use super::controls::TOOL_COUNT;
use super::{Workspace, style};
use crate::layout::{EDGE, PRESETS_BAR, TRAY, photo_rect, toolbar_home};

pub(super) const GRIP: f32 = 16.0;
/// The side of a `ButtonSize::One` icon button.
pub(super) const BUTTON: f32 = 28.0;
const BUTTON_GAP: f32 = 4.0;
/// From the card's outer edge to the grip and buttons, its 1px border included.
pub(super) const INSET: f32 = 6.0;
pub(super) const SIZE: [f32; 2] =
    [2.0 * INSET + GRIP + TOOL_COUNT as f32 * (BUTTON_GAP + BUTTON), 2.0 * INSET + BUTTON];

impl Workspace {
    pub(super) fn toolbar_position(&self, cx: &App) -> [f32; 2] {
        let photo = photo_rect(self.area);
        let mut home = toolbar_home(photo, self.viewport.read(cx).shown_size(), SIZE[0]);
        if self.tray_open {
            let tray_top = self.area[1] - PRESETS_BAR - TRAY;
            home[1] = home[1].min(tray_top - SIZE[1] - EDGE / 2.0);
        }
        self.layout.toolbar(home, SIZE, self.area)
    }

    pub(super) fn toolbar(&self, cx: &App) -> AnyElement {
        let chrome = self.look.chrome();
        let [x, y] = self.toolbar_position(cx);
        style::card(&chrome)
            .debug_selector(|| "toolbar".into())
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(SIZE[0]))
            .h(px(SIZE[1]))
            .flex()
            .items_center()
            .gap(px(BUTTON_GAP))
            .p(px(INSET - 1.0))
            .child(self.controls.toolbar_grip.clone())
            .children(self.controls.tools.iter().cloned())
            .into_any_element()
    }
}
