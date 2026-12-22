//! opencr: a GPU raw develop app, built on the Luma SDK with the Radix look and the shell-2026 layout.
//!
//! - `develop_panel`: the sidebar of sliders and pickers bound to the viewport's adjustments.
//! - `app`, `titlebar`, `style`: the shell around them.
//! - `cli`, `render`: `opencr --render` draws one frame headlessly to a PNG.

mod app;
mod cli;
mod develop_panel;
mod render;
mod style;
#[cfg(test)]
mod tests;
mod titlebar;

use gpui::{KeyBinding, Menu, MenuItem, actions};
use opencr_core::assets::Assets;
#[cfg(target_os = "macos")]
use opencr_core::native_appearance;
use opencr_core::{Open, Quit, ToggleOriginal, engine, histogram_view, quit, theme, viewport};

actions!(
    opencr,
    [
        ToggleCrop,
        ApplyCrop,
        CancelCrop,
        SwapCropRatio,
        RotateLeft,
        RotateRight,
        FlipHorizontal,
        FlipVertical
    ]
);

pub(crate) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-o", Open, None),
        // As in Lightroom.
        KeyBinding::new("\\", ToggleOriginal, None),
        KeyBinding::new("r", ToggleCrop, None),
        KeyBinding::new("enter", ApplyCrop, None),
        KeyBinding::new("escape", CancelCrop, None),
        KeyBinding::new("x", SwapCropRatio, None),
        KeyBinding::new("cmd-[", RotateLeft, None),
        KeyBinding::new("cmd-]", RotateRight, None),
    ]);
}

fn main() {
    // Warnings from everything, and opencr's own notes; `RUST_LOG` overrides both.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,opencr=info,opencr_core=info"))
        .init();
    let path = match cli::parse(std::env::args_os().skip(1)) {
        Ok(cli::Command::Window(path)) => path,
        Ok(cli::Command::Render(options)) => {
            if let Err(error) = render::run(&options) {
                eprintln!("opencr --render: {error:#}");
                std::process::exit(1);
            }
            return;
        }
        Err(error) => {
            eprintln!("opencr: {error:#}");
            std::process::exit(2);
        }
    };
    // The first `Look` built in a process pays a one-time setup cost; do it while the platform starts.
    std::thread::spawn(|| drop(theme::default_look()));
    luma_app_parley::application().with_assets(Assets).run(move |cx| {
        luma_app_parley::install(cx);
        cx.on_action(quit);
        bind_keys(cx);
        cx.set_menus([
            Menu::new("opencr").items([MenuItem::action("Open…", Open), MenuItem::action("Quit", Quit)]),
            Menu::new("Image").items([
                MenuItem::action("Show Original", ToggleOriginal),
                MenuItem::action("Crop", ToggleCrop),
                MenuItem::action("Rotate Left", RotateLeft),
                MenuItem::action("Rotate Right", RotateRight),
                MenuItem::action("Flip Horizontal", FlipHorizontal),
                MenuItem::action("Flip Vertical", FlipVertical),
            ]),
        ]);
        if let Err(error) = xgpui_luma::init(cx).and_then(|_| {
            xgpui_luma::focus::bind_default_focus_keys(cx);
            xgpui_luma::key_handling::bind_default_control_keys(cx);
            titlebar::open(cx, path).map(|_| ())
        }) {
            eprintln!("failed to open opencr: {error:?}");
        }
    });
}
