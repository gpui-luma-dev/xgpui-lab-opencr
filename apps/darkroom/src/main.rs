//! darkroom: the Darkroom studio, an alternative layout over opencr's engine and viewport.
mod darkroom;

use std::path::PathBuf;

use gpui::{KeyBinding, Menu, MenuItem};
use opencr_core::assets::Assets;
#[cfg(target_os = "macos")]
use opencr_core::native_appearance;
use opencr_core::{Open, Quit, ToggleOriginal, engine, histogram_view, quit, theme, viewport};

const USAGE: &str = "usage: darkroom [file.dng]";

/// The file to open, if any.
fn parse(args: impl IntoIterator<Item = std::ffi::OsString>) -> Result<Option<PathBuf>, String> {
    let mut file = None;
    for arg in args {
        match arg.to_str() {
            Some(flag) if flag.starts_with("--") => return Err(format!("unknown option {flag}\n{USAGE}")),
            _ if file.is_some() => return Err(format!("more than one file given\n{USAGE}")),
            _ => file = Some(PathBuf::from(arg)),
        }
    }
    Ok(file)
}

fn main() {
    // Warnings from everything, and darkroom's own notes; `RUST_LOG` overrides both.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,darkroom=info,opencr_core=info"))
        .init();
    let path = match parse(std::env::args_os().skip(1)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("darkroom: {error}");
            std::process::exit(2);
        }
    };
    // The first `Look` built in a process pays a one-time setup cost; do it while the platform starts.
    std::thread::spawn(|| drop(theme::default_look()));
    luma_app_parley::application().with_assets(Assets).run(move |cx| {
        luma_app_parley::install(cx);
        cx.on_action(quit);
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-o", Open, None),
            KeyBinding::new("\\", ToggleOriginal, None),
        ]);
        cx.set_menus([
            Menu::new("darkroom").items([MenuItem::action("Open…", Open), MenuItem::action("Quit", Quit)]),
            Menu::new("Image").items([MenuItem::action("Show Original", ToggleOriginal)]),
        ]);
        if let Err(error) = xgpui_luma::init(cx).and_then(|_| {
            xgpui_luma::focus::bind_default_focus_keys(cx);
            xgpui_luma::key_handling::bind_default_control_keys(cx);
            darkroom::open(cx, path).map(|_| ())
        }) {
            eprintln!("failed to open darkroom: {error:?}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_at_most_one_file_and_no_options() {
        for (args, expected) in [
            (vec![], Some(None)),
            (vec!["a.dng"], Some(Some(PathBuf::from("a.dng")))),
            (vec!["a.dng", "b.dng"], None),
            (vec!["--render"], None),
        ] {
            assert_eq!(parse(args.iter().map(Into::into)).ok(), expected, "{args:?}");
        }
    }
}
