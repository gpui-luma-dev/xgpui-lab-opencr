//! bwlab: the BW Lab workspace. It shows opencr's viewport on an open work surface with movable
//! panels; the black-and-white pipeline is not built yet.
//!
//! `layout` decides where everything goes; `workspace` draws it and handles input.
mod layout;
mod workspace;

use std::path::PathBuf;

use gpui::{KeyBinding, Menu, MenuItem};
use opencr_core::assets::Assets;
use opencr_core::{Open, Quit};

const USAGE: &str = "usage: bwlab [file.dng | file.jpg | file.jpeg]";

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
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,bwlab=info,opencr_core=info"))
        .init();
    let path = match parse(std::env::args_os().skip(1)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("bwlab: {error}");
            std::process::exit(2);
        }
    };
    gpui_platform::application().with_assets(Assets).run(move |cx| {
        // Nothing reopens the window, so closing it ends the app.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None), KeyBinding::new("cmd-o", Open, None)]);
        cx.set_menus([Menu::new("bwlab").items([
            MenuItem::action("Open…", Open),
            MenuItem::action("Full Screen", workspace::ToggleFullScreen),
            MenuItem::action("Quit", Quit),
        ])]);
        if let Err(error) = xgpui_luma::init(cx).and_then(|_| {
            xgpui_luma::focus::bind_default_focus_keys(cx);
            xgpui_luma::key_handling::bind_default_control_keys(cx);
            workspace::bind_keys(cx);
            let window = workspace::open(cx, path)?;
            cx.on_action(move |_: &Quit, cx| {
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| window.request_close(cx));
                });
            });
            Ok(())
        }) {
            eprintln!("failed to open bwlab: {error:?}");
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
            (vec!["a.JPG"], Some(Some(PathBuf::from("a.JPG")))),
            (vec!["a.dng", "b.dng"], None),
            (vec!["--render"], None),
        ] {
            assert_eq!(parse(args.iter().map(Into::into)).ok(), expected, "{args:?}");
        }
    }
}
