//! Photo controls shared by applications. Hosts own layout and tool visibility.
//! Observe the viewport for image edits and the zone selector for mask changes.
//!
//! Create controls once in the host's constructor. A host with collapsible panels
//! should also clear the mask when the Zone System panel is hidden.
//!
//! ```no_run
//! use std::sync::Arc;
//! use gpui::{AppContext, Context, Entity};
//! use opencr_core::{tools::{LevelsEditor, ZoneSystem}, viewport::Viewport};
//! use xgpui_luma_look_radix::Look;
//!
//! fn tools<T: 'static>(
//!     viewport: &Entity<Viewport>,
//!     look: &Arc<Look>,
//!     cx: &mut Context<T>,
//! ) -> (LevelsEditor, Entity<ZoneSystem>) {
//!     let levels = LevelsEditor::new(look, viewport, cx);
//!     let zones = cx.new(|cx| ZoneSystem::new(look, cx));
//!     cx.observe(viewport, |_, _, cx| cx.notify()).detach();
//!     let viewport = viewport.clone();
//!     cx.observe(&zones, move |_, zones, cx| {
//!         let mask = zones.read(cx).mask();
//!         viewport.update(cx, |view, cx| view.set_zone_mask(mask, cx));
//!         cx.notify();
//!     }).detach();
//!     (levels, zones)
//! }
//! ```
//!
//! Render [LevelsEditor::view] with the current chrome and pass the viewport's
//! displayed histogram to [ZoneSystem::view]. The editor reads the same displayed
//! histogram directly from the viewport.
mod levels;
mod zones;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use gpui::{App, Entity};
use xgpui_luma::controls::button::Button;

pub use levels::LevelsEditor;
pub use zones::{Channel, ZoneSystem};

/// State a button draws from. The button is redrawn only when it changes.
#[derive(Clone, Default)]
pub struct ButtonFlag(Arc<AtomicBool>);

impl ButtonFlag {
    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set(&self, value: bool, button: &Entity<Button>, cx: &mut App) {
        if self.0.swap(value, Ordering::Relaxed) != value {
            button.update(cx, |_, cx| cx.notify());
        }
    }
}
