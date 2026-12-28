//! The workspace driven through its window.
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use xgpui_luma::theme::ThemeMode;

use super::move_handle::NUDGE;
use super::style::FONT;
use super::toolbar::INSET;
use super::*;
use crate::layout::{EDGE, HEADER, LEFT_COLUMN, MARGIN, Place, RIGHT_COLUMN};

/// A workspace with the app's keys bound, in a test app.
fn start() -> (TestAppContext, WindowHandle<Workspace>) {
    let app = TestAppContext::single();
    let window = app.update(|cx| {
        xgpui_luma::init(cx).unwrap();
        xgpui_luma::focus::bind_default_focus_keys(cx);
        xgpui_luma::key_handling::bind_default_control_keys(cx);
        bind_keys(cx);
        open(cx, None).unwrap()
    });
    (app, window)
}

/// The window, drawn at a fixed size.
fn visual(app: &TestAppContext, window: WindowHandle<Workspace>) -> VisualTestContext {
    let cx = VisualTestContext::from_window(window.into(), app);
    cx.simulate_resize(size(px(1400.0), px(900.0)));
    cx.run_until_parked();
    cx
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let center = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not shown")).center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
}

#[test]
fn the_panel_buttons_and_arrow_keys_change_the_layout() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    let layout = |cx: &mut VisualTestContext| window.update(cx, |this, _, _| this.layout.clone()).unwrap();

    let photo = cx.debug_bounds("photo").unwrap();
    let docked = cx.debug_bounds("panel-inspector").unwrap();
    assert!(photo.right() <= docked.left(), "the photo keeps out of the panels' column");

    // Closing or docking panels leaves it where it is.
    click(&mut cx, "inspector-close");
    assert_eq!(cx.debug_bounds("photo").unwrap(), photo);

    click(&mut cx, "masks-collapse");
    assert_eq!(cx.debug_bounds("panel-masks").unwrap().size.height, px(HEADER));
    click(&mut cx, "masks-pin");
    assert!(layout(&mut cx).panel(PanelId::Masks).pinned);
    click(&mut cx, "masks-close");
    assert!(cx.debug_bounds("panel-masks").is_none());

    click(&mut cx, "loupe-grip");
    let before = cx.debug_bounds("panel-loupe").unwrap();
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("panel-loupe").unwrap().left(), before.left() + px(NUDGE));

    let toolbar = |cx: &mut VisualTestContext| cx.debug_bounds("toolbar").unwrap();
    assert!(cx.debug_bounds("presets-tray").is_none(), "the tray starts closed");
    click(&mut cx, "tray");
    let tray = cx.debug_bounds("presets-tray").unwrap();
    assert!(toolbar(&mut cx).bottom() <= tray.top(), "the toolbar sits above the tray");
    click(&mut cx, "tray-close");
    assert!(cx.debug_bounds("presets-tray").is_none());
    click(&mut cx, "tray");
    assert!(cx.debug_bounds("presets-tray").is_some());
    click(&mut cx, "tray");
    assert!(cx.debug_bounds("presets-tray").is_none(), "the presets button closes it too");
    click(&mut cx, "tray");
    assert!(cx.debug_bounds("presets-tray").is_some());

    click(&mut cx, "theme");
    window.update(&mut cx, |this, _, _| assert_eq!(this.look.mode(), ThemeMode::Light)).unwrap();
}

#[test]
fn the_toolbar_starts_under_the_photo_and_can_be_dragged() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    // A wide photo leaves room below it in its area.
    window
        .update(&mut cx, |this, _, cx| {
            this.viewport.update(cx, |viewport, cx| {
                viewport.pretend_image([3000, 1000]);
                cx.notify();
            })
        })
        .unwrap();
    cx.run_until_parked();
    let photo = cx.debug_bounds("photo").unwrap();
    let toolbar = cx.debug_bounds("toolbar").unwrap();
    let bottom = photo.center().y + photo.size.width / 6.0;
    assert!((toolbar.top() - bottom - px(EDGE / 2.0)).abs() < px(1.0), "{toolbar:?} {bottom:?}");

    // The grip and buttons sit the same distance inside every edge.
    let grip = cx.debug_bounds("toolbar-grip").unwrap();
    let last = cx.debug_bounds("tool-crop").unwrap();
    let inset = px(INSET);
    assert_eq!(grip.left() - toolbar.left(), inset, "{grip:?} {toolbar:?}");
    assert_eq!(toolbar.right() - last.right(), inset, "{last:?} {toolbar:?}");
    assert_eq!(last.top() - toolbar.top(), inset);
    assert_eq!(toolbar.bottom() - last.bottom(), inset);

    let from = cx.debug_bounds("toolbar-grip").unwrap().center();
    let to = from + gpui::point(px(-200.0), px(-300.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from + gpui::point(px(8.0), px(0.0)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let dropped = cx.debug_bounds("toolbar").unwrap();
    assert_eq!(dropped.origin, toolbar.origin + (to - from));

    // Its handle is a button, so it takes the arrow keys.
    click(&mut cx, "toolbar-grip");
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    let nudged = cx.debug_bounds("toolbar").unwrap();
    assert_eq!(nudged.origin, dropped.origin - gpui::point(px(0.0), px(NUDGE)));

    window.update(&mut cx, |this, _, cx| this.panels_command("pin-all", cx)).unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("toolbar").unwrap(), nudged, "pinned, it stays put");
}

#[test]
fn shift_tab_leaves_only_the_photo_and_brings_the_rest_back() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    // A control in a panel has the focus when the panels go away.
    click(&mut cx, "masks-collapse");
    click(&mut cx, "tray");
    let before = cx.debug_bounds("photo").unwrap();
    let hidden = ["panel-masks", "panel-inspector", "toolbar", "presets-tray", "tray"];

    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    for selector in hidden {
        assert!(cx.debug_bounds(selector).is_none(), "{selector} is hidden");
    }
    let alone = cx.debug_bounds("photo").unwrap();
    assert_eq!(alone.origin, gpui::point(px(MARGIN), px(TOP_BAR + MARGIN)));
    assert_eq!(alone.size, size(px(1400.0 - 2.0 * MARGIN), px(900.0 - TOP_BAR - 2.0 * MARGIN)));

    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    for selector in hidden {
        assert!(cx.debug_bounds(selector).is_some(), "{selector} is back");
    }
    assert_eq!(cx.debug_bounds("photo").unwrap(), before);
}

#[test]
fn the_presets_tray_fits_its_list() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    click(&mut cx, "tray");
    let width = |cx: &mut VisualTestContext, count: usize| {
        window
            .update(cx, |this, _, cx| {
                this.presets = vec!["Preset".into(); count];
                assert_eq!(this.look.typography().font.sans.family, FONT);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        cx.debug_bounds("presets-tray").unwrap().size.width
    };
    let between = px(1400.0 - LEFT_COLUMN - RIGHT_COLUMN - 2.0 * EDGE);
    assert!(width(&mut cx, 3) < px(340.0), "three presets make a small tray");
    assert_eq!(width(&mut cx, 40), between, "a long list fills the space and scrolls");
}

#[test]
fn dock_preview_matches_the_drop_and_docks_hide_with_the_surround() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    let photo = cx.debug_bounds("photo").unwrap();
    let left = cx.debug_bounds("dock-Left").unwrap();
    let right = cx.debug_bounds("dock-Right").unwrap();
    assert_eq!(left.right(), photo.left());
    assert_eq!(right.left(), photo.right());

    let from = cx.debug_bounds("loupe-grip").unwrap().center();
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for to in [from + gpui::point(px(8.0), px(8.0)), photo.center(), right.center()] {
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        if to == photo.center() {
            assert!(cx.debug_bounds("dock-preview").is_none());
        }
    }
    let preview = cx.debug_bounds("dock-preview").unwrap();
    cx.simulate_mouse_up(right.center(), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("panel-loupe").unwrap(), preview);
    assert_eq!(cx.debug_bounds("photo").unwrap(), photo);
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    assert!(cx.debug_bounds("dock-Left").is_none() && cx.debug_bounds("dock-Right").is_none());
}

#[test]
fn a_dragged_panel_lands_where_it_is_let_go() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    let place =
        |cx: &mut VisualTestContext| window.update(cx, |this, _, _| this.layout.panel(PanelId::Masks).place).unwrap();
    let drag = |cx: &mut VisualTestContext, to: Point<Pixels>| {
        let from = cx.debug_bounds("masks-handle").expect("the handle").center();
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + gpui::point(px(8.0), px(8.0)), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };

    let before = cx.debug_bounds("panel-masks").unwrap();
    let from = cx.debug_bounds("masks-handle").unwrap().center();
    drag(&mut cx, from + gpui::point(px(400.0), px(200.0)));
    let after = cx.debug_bounds("panel-masks").unwrap();
    assert_eq!(after.origin, before.origin + gpui::point(px(400.0), px(200.0)), "it stays under the pointer");

    // The pointer chooses a dock, even over another panel. Pull back to the photo to detach.
    for (x, side) in [(1200.0, Side::Right), (100.0, Side::Left)] {
        drag(&mut cx, gpui::point(px(x), px(300.0)));
        assert_eq!(place(&mut cx), Place::Docked(side));
        assert!(cx.debug_bounds("dock-preview").is_none());
    }
    for x in [700.0, 900.0] {
        drag(&mut cx, gpui::point(px(x), px(300.0)));
        assert!(matches!(place(&mut cx), Place::Float { .. }), "{x}");
    }

    // The handle drags as the title does.
    let before = cx.debug_bounds("panel-masks").unwrap();
    let grip = cx.debug_bounds("masks-grip").unwrap().center();
    let to = grip + gpui::point(px(-120.0), px(90.0));
    cx.simulate_mouse_down(grip, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(grip + gpui::point(px(8.0), px(0.0)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("panel-masks").unwrap().origin, before.origin + (to - grip));

    click(&mut cx, "masks-pin");
    let pinned = place(&mut cx);
    drag(&mut cx, gpui::point(px(400.0), px(400.0)));
    assert_eq!(place(&mut cx), pinned, "a pinned panel doesn't drag");
}

#[test]
fn the_menus_dock_hide_and_reset_panels() {
    let (app, window) = start();
    window
        .update(&mut app.clone(), |this, _, cx| {
            this.panel_command(PanelId::Loupe, "right", cx);
            assert_eq!(this.layout.panel(PanelId::Loupe).place, Place::Docked(Side::Right));
            this.panels_command("masks", cx);
            assert!(this.layout.panel(PanelId::Masks).hidden);
            this.panels_command("pin-all", cx);
            assert!(this.layout.all_pinned());
            this.panels_command("reset-layout", cx);
            assert_eq!(this.layout, Layout::default());
        })
        .unwrap();
}

// The test window can't show that it covers the screen, so this checks only what is drawn.
#[test]
fn f_shows_the_photo_alone_and_escape_goes_back() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    let press = |cx: &mut VisualTestContext, key| {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    };
    let before = cx.debug_bounds("photo").unwrap();

    for leave in ["escape", "f"] {
        press(&mut cx, "f");
        let photo = cx.debug_bounds("photo").unwrap();
        assert_eq!(photo, Bounds::new(Point::default(), size(px(1400.0), px(900.0))));
        assert!(cx.debug_bounds("toolbar").is_none() && cx.debug_bounds("panel-masks").is_none());

        press(&mut cx, leave);
        assert_eq!(cx.debug_bounds("photo").unwrap(), before, "{leave} goes back");
        assert!(cx.debug_bounds("toolbar").is_some());
    }
}

#[test]
fn keys_still_work_after_the_focused_control_goes_away() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    let press = |cx: &mut VisualTestContext, key: &str| {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    };
    for button in ["masks-close", "tray", "tray-close"] {
        click(&mut cx, button);
        press(&mut cx, "shift-tab");
        assert!(cx.debug_bounds("toolbar").is_none(), "after {button}");
        press(&mut cx, "shift-tab");
    }
}

#[test]
fn the_collapse_arrow_turns_with_its_panel() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    for collapsed in [true, false] {
        click(&mut cx, "masks-collapse");
        let icon = if collapsed { "masks-collapsed" } else { "masks-expanded" };
        assert!(cx.debug_bounds(icon).is_some(), "{icon}");
    }
}
