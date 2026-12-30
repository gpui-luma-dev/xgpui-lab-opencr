//! Image processing, viewport and controls shared by the workspace applications.
//!
//! - `engine`: decode, color science and the GPU pipeline. It takes plain data and renders into a
//!   texture, with no UI types except `engine::present`.
//! - `editor`: shared document state, history, operations, scripting and scoped clients.
//! - `viewport`: the image view: camera, histogram, original toggle and the crop editor.
//! - `param`: the develop sliders, their ranges and how they read and write the adjustments.
//! - `tools`: reusable Levels and Zone System controls.
//! - `histogram_view`, `theme`, `assets`: shared presentation.

pub mod assets;
mod color_status;
pub mod engine;
pub mod editor;
pub mod histogram_view;
#[cfg(target_os = "macos")]
pub mod native_appearance;
pub mod param;
pub mod theme;
pub mod tools;
pub mod viewport;

use gpui::{App, actions};

actions!(opencr, [Quit, Open, ToggleOriginal]);

/// Handles [`Quit`].
pub fn quit(_: &Quit, cx: &mut App) {
    cx.quit();
}
