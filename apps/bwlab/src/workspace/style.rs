//! The look of the chrome: its colors, font and the card the floating pieces share.
use std::sync::Arc;

use gpui::{Div, div, prelude::*, px};
use xgpui_luma::theme::LumaChrome;
use xgpui_luma::theme::{FontFamilyToken, ThemeMode};
use xgpui_luma_look_radix::{Accent, Gray, Look};

/// The platform's interface font. The look's default, "System UI", is not a family macOS can load.
pub(super) const FONT: &str = ".SystemUIFont";
/// The corner radius of cards and tiles.
pub(super) const RADIUS: f32 = 6.0;

/// Neutral gray chrome, so it doesn't bias the reading of tones; the accent marks state.
pub(super) fn look(mode: ThemeMode) -> Arc<Look> {
    let look = Look::built_in();
    look.set_palettes(Accent::Orange, Gray::Gray);
    look.set_mode(mode);
    let mut fonts = look.typography().font;
    fonts.sans = FontFamilyToken { family: FONT.into() };
    look.set_fonts(fonts);
    Arc::new(look)
}

/// A bordered card that floats on the work surface and takes the pointer from what is under it.
pub(super) fn card(chrome: &LumaChrome) -> Div {
    panel_surface(chrome).occlude()
}

pub(super) fn panel_surface(chrome: &LumaChrome) -> Div {
    div().rounded(px(RADIUS)).bg(chrome.panel_background).border_1().border_color(chrome.border)
}
