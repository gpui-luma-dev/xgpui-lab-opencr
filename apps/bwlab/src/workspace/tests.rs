//! The workspace driven through its window.
mod client_parity;
mod suspension;
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use xgpui_luma::theme::ThemeMode;

use super::move_handle::NUDGE;
use super::style::FONT;
use super::toolbar::INSET;
use super::*;
use crate::layout::{EDGE, HEADER, LEFT_COLUMN, Place, RIGHT_COLUMN};

/// A workspace with the app's keys bound, in a test app.
fn start() -> (TestAppContext, WindowHandle<Workspace>) {
    start_with_examples(false)
}

fn start_with_examples(examples: bool) -> (TestAppContext, WindowHandle<Workspace>) {
    let app = TestAppContext::single();
    let window = app.update(|cx| {
        xgpui_luma::init(cx).unwrap();
        xgpui_luma::focus::bind_default_focus_keys(cx);
        xgpui_luma::key_handling::bind_default_control_keys(cx);
        bind_keys(cx);
        if examples {
            open(cx, None).unwrap()
        } else {
            open_with_masks(cx, None, Default::default()).unwrap()
        }
    });
    (app, window)
}

/// A short stack with room to exercise docking and reordering.
fn start_with_masks_and_loupe() -> (TestAppContext, WindowHandle<Workspace>) {
    let (mut app, window) = start();
    window
        .update(&mut app, |this, _, cx| {
            this.change(cx, |layout| *layout = Layout::with_masks_and_loupe());
        })
        .unwrap();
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
    let (app, window) = start_with_masks_and_loupe();
    let mut cx = visual(&app, window);
    let layout = |cx: &mut VisualTestContext| window.update(cx, |this, _, _| this.layout.clone()).unwrap();

    let photo = cx.debug_bounds("photo").unwrap();
    assert_eq!(photo, Bounds::new(gpui::point(px(0.0), px(TOP_BAR)), size(px(1400.0), px(900.0 - TOP_BAR))));

    // Closing or docking panels leaves it where it is.
    click(&mut cx, "adjustments-close");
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
    let bottom = px(450.0) + (photo.size.width - px(2.0 * FIT_SIDE)) / 6.0;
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
fn zoom_from_under_hidden_panels_stays_centered_and_dragging_cannot_pan() {
    let (app, window) = start_with_masks_and_loupe();
    let mut cx = visual(&app, window);
    window
        .update(&mut cx, |this, _, cx| {
            this.viewport.update(cx, |viewport, _| viewport.pretend_image([3000, 1000]));
        })
        .unwrap();
    cx.simulate_resize(size(px(1350.0), px(850.0)));
    cx.run_until_parked();
    let corners = |cx: &mut VisualTestContext| {
        window
            .update(cx, |this, _, cx| {
                [[0.0, 0.0], [1.0, 1.0]].map(|point| this.viewport.read(cx).window_point(point).unwrap())
            })
            .unwrap()
    };
    let zoom = |cx: &mut VisualTestContext, position| {
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(200.0))),
            ..Default::default()
        });
        cx.run_until_parked();
    };
    let left = cx.debug_bounds("panel-masks").unwrap().center();
    let right = cx.debug_bounds("panel-adjustments").unwrap().center();
    let fitted = corners(&mut cx);
    assert!((fitted[0].x - px(FIT_SIDE)).abs() < px(0.01));
    assert!((fitted[1].x - px(1350.0 - FIT_SIDE)).abs() < px(0.01));
    zoom(&mut cx, left);
    assert_eq!(corners(&mut cx), fitted, "panels block scroll");
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    zoom(&mut cx, left);
    let enlarged = corners(&mut cx);
    assert!(enlarged[1].x > fitted[1].x, "zoom from the left panel area");
    assert!((enlarged[0].x + enlarged[1].x - px(1350.0)).abs() < px(0.01));
    assert!((enlarged[0].y + enlarged[1].y - px(850.0)).abs() < px(0.01));
    let delta = gpui::point(px(-60.0), px(25.0));
    cx.simulate_mouse_down(right, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(right + delta, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(right + delta, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(corners(&mut cx), enlarged, "dragging cannot pan");
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    assert_eq!(corners(&mut cx), enlarged);
    for key in ["f", "escape"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        let [a, b] = corners(&mut cx);
        assert!((a.x + b.x - px(1350.0)).abs() < px(0.01));
        assert!((a.y + b.y - px(850.0)).abs() < px(0.01));
        assert!((b.x - a.x - (enlarged[1].x - enlarged[0].x)).abs() < px(0.01));
    }
}

#[test]
fn shift_tab_preserves_the_image_and_restores_the_work_panels() {
    let (app, window) = start_with_masks_and_loupe();
    let mut cx = visual(&app, window);
    window
        .update(&mut cx, |this, _, cx| {
            this.viewport.update(cx, |viewport, cx| {
                viewport.pretend_image([1200, 1800]);
                cx.notify();
            });
        })
        .unwrap();
    // Trigger a fit after installing the stand-in photo.
    cx.simulate_resize(size(px(1350.0), px(850.0)));
    cx.run_until_parked();
    let image = |cx: &mut VisualTestContext| {
        let bounds = cx.debug_bounds("photo").unwrap();
        let corners = window
            .update(cx, |this, _, cx| {
                [[0.0, 0.0], [1.0, 1.0]].map(|point| this.viewport.read(cx).window_point(point).unwrap())
            })
            .unwrap();
        (bounds, corners)
    };
    let before = image(&mut cx);
    click(&mut cx, "masks-collapse");
    for tray_open in [false, true] {
        if tray_open {
            click(&mut cx, "tray");
        }
        assert_eq!(image(&mut cx), before);
        let controls = ["panel-masks", "panel-loupe", "panel-adjustments", "toolbar", "tray", "presets-tray"];
        let positions = controls.map(|name| cx.debug_bounds(name));
        assert_eq!(cx.debug_bounds("presets-tray").is_some(), tray_open);
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        for selector in controls {
            assert!(cx.debug_bounds(selector).is_none(), "{selector} is hidden");
        }
        assert_eq!(image(&mut cx), before);
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        assert_eq!(controls.map(|name| cx.debug_bounds(name)), positions);
        assert_eq!(image(&mut cx), before);
    }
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
fn a_dragged_panel_lands_where_it_is_let_go() {
    let (app, window) = start_with_masks_and_loupe();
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

    // A drop above Adjustments inserts before it, then the bottom of the left stack appends.
    drag(&mut cx, gpui::point(px(1200.0), px(300.0)));
    assert_eq!(place(&mut cx), Place::Docked(Side::Right));
    let card = |cx: &mut VisualTestContext, selector| cx.debug_bounds(selector).unwrap();
    let docked = card(&mut cx, "panel-masks");
    assert!(docked.bottom() < card(&mut cx, "panel-adjustments").top());
    drag(&mut cx, gpui::point(px(700.0), px(300.0)));
    assert_eq!(card(&mut cx, "panel-masks").size, docked.size);
    drag(&mut cx, gpui::point(px(1200.0), px(300.0)));
    drag(&mut cx, gpui::point(px(100.0), px(700.0)));
    assert_eq!(place(&mut cx), Place::Docked(Side::Left));
    assert!(card(&mut cx, "panel-loupe").bottom() < card(&mut cx, "panel-masks").top());
    drag(&mut cx, gpui::point(px(100.0), px(120.0)));
    assert!(card(&mut cx, "panel-masks").bottom() < card(&mut cx, "panel-loupe").top());
    drag(&mut cx, gpui::point(px(100.0), px(540.0)));
    assert!(card(&mut cx, "panel-loupe").bottom() < card(&mut cx, "panel-masks").top());
    drag(&mut cx, gpui::point(px(700.0), px(300.0)));
    assert!(matches!(place(&mut cx), Place::Float { .. }));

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
    let (app, window) = start_with_masks_and_loupe();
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
    let (app, window) = start_with_masks_and_loupe();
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
    let (app, window) = start_with_masks_and_loupe();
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
    let (app, window) = start_with_masks_and_loupe();
    let mut cx = visual(&app, window);
    for collapsed in [true, false] {
        click(&mut cx, "masks-collapse");
        let icon = if collapsed { "masks-collapsed" } else { "masks-expanded" };
        assert!(cx.debug_bounds(icon).is_some(), "{icon}");
    }
}

#[test]
fn new_panel_creates_independent_blank_panels() {
    let (app, window) = start_with_masks_and_loupe();
    let mut cx = visual(&app, window);
    click(&mut cx, "masks-collapse");

    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    for _ in 0..2 {
        click(&mut cx, "panels");
        click(&mut cx, "menu-row-new-panel");
    }
    let first = cx.debug_bounds("panel-blank-1").unwrap();
    let second = cx.debug_bounds("panel-blank-2").unwrap();
    assert_eq!(first.size, size(px(260.0), px(240.0)));
    assert_ne!(first.origin, second.origin);
    click(&mut cx, "blank-2-collapse");
    assert_eq!(cx.debug_bounds("panel-blank-1").unwrap(), first);
    assert_eq!(cx.debug_bounds("panel-blank-2").unwrap().size.height, px(HEADER));
    click(&mut cx, "blank-2-close");
    assert!(cx.debug_bounds("panel-blank-2").is_none());
    window.update(&mut cx, |this, _, cx| this.panels_command("blank-2", cx)).unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("panel-blank-2").is_some());
    window
        .update(&mut cx, |this, _, cx| {
            this.panels_command("reset-layout", cx);
            assert_eq!(this.layout, Layout::default());
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.debug_bounds("panel-blank-1").is_none());
    assert!(cx.debug_bounds("panel-blank-2").is_none());
}

#[test]
fn an_empty_host_accepts_a_grip_drop_and_reflows_on_collapse_and_close() {
    let (app, window) = start_with_masks_and_loupe();
    let mut cx = visual(&app, window);
    click(&mut cx, "adjustments-close");
    let photo = cx.debug_bounds("photo").unwrap();
    let drag = |cx: &mut VisualTestContext, selector, x, y| {
        let from = cx.debug_bounds(selector).unwrap().center();
        let to = gpui::point(px(x), px(y));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + gpui::point(px(8.0), px(8.0)), MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    drag(&mut cx, "masks-grip", 1250.0, 650.0);
    let masks = cx.debug_bounds("panel-masks").unwrap();
    assert_eq!(masks.left(), px(1400.0 - RIGHT_COLUMN + crate::layout::GAP));
    assert_eq!(cx.debug_bounds("panel-loupe").unwrap().top(), masks.top());
    click(&mut cx, "panels");
    click(&mut cx, "menu-row-new-panel");
    drag(&mut cx, "blank-1-handle", 1250.0, 630.0);
    assert!(cx.debug_bounds("panel-blank-1").unwrap().top() > masks.bottom());
    click(&mut cx, "masks-collapse");
    assert_eq!(cx.debug_bounds("panel-blank-1").unwrap().top(), masks.top() + px(HEADER + crate::layout::GAP));
    click(&mut cx, "masks-close");
    assert_eq!(cx.debug_bounds("panel-blank-1").unwrap().top(), masks.top());
    assert_eq!(cx.debug_bounds("photo").unwrap(), photo);
}

#[test]
fn a_long_host_scrolls_and_a_scrolled_panel_detaches_at_the_pointer() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    window
        .update(&mut cx, |this, _, cx| {
            for number in 1..=3 {
                this.panels_command("new-panel", cx);
                this.panel_command(PanelId::Blank(number), "left", cx);
            }
        })
        .unwrap();
    cx.run_until_parked();
    for _ in 0..6 {
        cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(px(100.0), px(180.0)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-160.0))),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    let last = cx.debug_bounds("panel-blank-3").unwrap();
    assert!(last.bottom() <= px(900.0), "{last:?}");
    let from = cx.debug_bounds("blank-3-handle").unwrap().center();
    let to = gpui::point(px(640.0), px(400.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from + gpui::point(px(10.0), px(0.0)), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("panel-blank-3").unwrap().origin, last.origin + (to - from));
}

#[test]
fn cancelling_a_panel_transfer_leaves_the_stack_intact() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    let initial = cx.debug_bounds("panel-original-image").unwrap();
    let pin = cx.debug_bounds("original-image-pin").unwrap();
    let from = cx.debug_bounds("original-image-handle").unwrap().center();
    let to = cx.debug_bounds("panel-adjustments").unwrap().center();
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let moved = cx.debug_bounds("panel-original-image").unwrap();
    assert_eq!(moved.origin, initial.origin + (to - from));
    assert_eq!(moved.size, initial.size);
    assert_eq!(cx.debug_bounds("original-image-pin").unwrap().origin, pin.origin + (to - from));
    let middle = gpui::point(px(640.0), px(270.0));
    cx.simulate_mouse_move(middle, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("panel-original-image").unwrap().origin, initial.origin + (middle - from));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("panel-original-image").unwrap(), initial);
    window
        .update(&mut cx, |this, _, _| {
            assert!(this.dragging_panel.is_none());
            assert_eq!(this.layout, Layout::default());
        })
        .unwrap();
}

#[test]
fn fitted_photos_stay_centered_in_the_application_window() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    for (image, width, height) in [([3000, 1000], 1350.0, 850.0), ([1000, 3000], 1100.0, 760.0)] {
        window
            .update(&mut cx, |this, _, cx| {
                this.viewport.update(cx, |viewport, _| viewport.pretend_image(image));
            })
            .unwrap();
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        for key in ["shift-tab", "shift-tab", "f", "escape"] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            let center = window
                .update(&mut cx, |this, _, cx| this.viewport.read(cx).window_point([0.5, 0.5]).unwrap())
                .unwrap();
            assert!((center.x - px(width / 2.0)).abs() < px(0.01), "{key}: {center:?}");
            assert!((center.y - px(height / 2.0)).abs() < px(0.01), "{key}: {center:?}");
        }
    }
}

#[test]
fn named_stubs_toggle_from_the_panels_menu_and_reset_to_the_starting_layout() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    cx.simulate_resize(size(px(1400.), px(1150.)));
    cx.run_until_parked();
    let photo = cx.debug_bounds("photo").unwrap();
    for panel in [
        "panel-masks",
        "panel-original-image",
        "panel-histogram",
        "panel-zone-system",
        "panel-levels",
        "panel-adjustments",
    ] {
        let bounds = cx.debug_bounds(panel).unwrap();
        assert!(bounds.size.height > px(HEADER) && bounds.bottom() <= px(1150.), "{panel} {bounds:?}");
    }
    for (item, panel) in [
        ("menu-row-filters", "panel-filters"),
        ("menu-row-presets", "panel-presets"),
        ("menu-row-history", "panel-history"),
        ("menu-row-loupe", "panel-loupe"),
        ("menu-row-sensitivity", "panel-sensitivity"),
    ] {
        assert!(cx.debug_bounds(panel).is_none());
        click(&mut cx, "panels");
        click(&mut cx, item);
        // ListBox applies the measured scroll offset on the following frame.
        cx.update(|window, app| window.simulate_next_frame(app));
        cx.run_until_parked();
        let bounds = cx.debug_bounds(panel).unwrap();
        assert!(bounds.top() >= px(TOP_BAR) && bounds.bottom() <= px(1150.0), "{panel} {bounds:?}");
    }
    assert!(cx.debug_bounds("presets-tray").is_none());
    assert_eq!(cx.debug_bounds("photo").unwrap(), photo);
    click(&mut cx, "panels");
    click(&mut cx, "menu-row-reset-layout");
    window.update(&mut cx, |this, _, _| assert_eq!(this.layout, Layout::default())).unwrap();
}

#[test]
fn histogram_plot_follows_panel_visibility() {
    let (app, window) = start();
    let mut cx = visual(&app, window);

    let plot = cx.debug_bounds("histogram-plot").unwrap();
    assert!(plot.size.height >= px(90.0));
    click(&mut cx, "histogram-collapse");
    assert!(cx.debug_bounds("histogram-plot").is_none());
    click(&mut cx, "histogram-collapse");
    assert!(cx.debug_bounds("histogram-plot").is_some());
    click(&mut cx, "histogram-close");
    assert!(cx.debug_bounds("histogram-plot").is_none());
}

#[test]
fn zone_system_shares_the_photo_and_fits_the_narrow_dock() {
    use opencr_core::tools::Channel;
    let (app, window) = start();
    let mut cx = visual(&app, window);
    click(&mut cx, "masks-collapse");
    let state = |cx: &mut VisualTestContext| {
        window
            .update(cx, |this, _, cx| {
                let zones = this.zones.read(cx);
                (zones.channel(), zones.selected(), zones.enabled())
            })
            .unwrap()
    };
    let photo = cx.debug_bounds("photo").unwrap();
    assert_eq!(state(&mut cx), (Channel::Luma, Default::default(), true));
    window
        .update(&mut cx, |this, _, cx| {
            if let Some(path) = std::env::var_os("OPENCR_JPEG") {
                this.open_path(path.into(), cx);
            }
        })
        .unwrap();
    cx.run_until_parked();
    let counts = |cx: &mut VisualTestContext| {
        window.update(cx, |this, _, cx| this.viewport.read(cx).histogram().cloned()).unwrap()
    };
    let cached = counts(&mut cx);
    assert_eq!(cached.is_some(), std::env::var_os("OPENCR_JPEG").is_some());
    let plot = cx.debug_bounds("zone-plot").unwrap();
    let first = cx.debug_bounds("zone-all").unwrap();
    let last = cx.debug_bounds("zone-10").unwrap();
    assert!(first.left() >= plot.left() && last.right() <= plot.right(), "{first:?} {last:?} {plot:?}");
    assert!(plot.size.height > px(110.0), "{plot:?}");
    let mut picks = opencr_core::engine::histogram::Zones::default();
    for (id, zone) in [("zone-4", 4), ("zone-6", 6)] {
        click(&mut cx, id);
        picks.toggle(zone);
    }
    for (id, channel) in [
        ("zone-RGB", Channel::Rgb),
        ("zone-R", Channel::Red),
        ("zone-G", Channel::Green),
        ("zone-B", Channel::Blue),
        ("zone-L", Channel::Luma),
    ] {
        click(&mut cx, id);
        assert_eq!(state(&mut cx), (channel, picks, true));
    }
    click(&mut cx, "zone-all");
    assert_eq!(state(&mut cx), (Channel::Luma, picks, false));
    click(&mut cx, "zone-all");
    click(&mut cx, "zone-4");
    picks.toggle(4);
    assert_eq!(state(&mut cx), (Channel::Luma, picks, true));
    assert!(cx.debug_bounds("histogram-plot").is_some());
    assert!(cx.debug_bounds("zone-plot").is_some());
    if let Some(cached) = cached {
        assert!(Arc::ptr_eq(&cached, &counts(&mut cx).unwrap()));
    }
    assert_eq!(cx.debug_bounds("photo").unwrap(), photo);
}

#[test]
fn original_image_panel_fits_the_color_photo_without_moving_the_work_surface() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    let photo = cx.debug_bounds("photo").unwrap();
    assert!(cx.debug_bounds("original-thumbnail").is_none());
    if let Some(path) = std::env::var_os("OPENCR_JPEG") {
        window.update(&mut cx, |this, _, cx| this.open_path(path.into(), cx)).unwrap();
        cx.run_until_parked();
        let panel = cx.debug_bounds("panel-original-image").unwrap();
        let image = cx.debug_bounds("original-thumbnail").unwrap();
        assert!(panel.contains(&image.origin) && panel.contains(&image.bottom_right()), "{image:?} {panel:?}");
        window
            .update(&mut cx, |this, _, cx| assert_eq!(this.viewport.read(cx).adjustments().saturation, -1.0))
            .unwrap();
    }
    assert_eq!(cx.debug_bounds("photo").unwrap(), photo);
}

#[test]
fn compare_divider_drags_over_the_photo_without_changing_its_camera() {
    let (app, window) = start();
    let mut cx = visual(&app, window);
    click(&mut cx, "tool-compare");
    assert!(cx.debug_bounds("compare-divider").is_none());
    window
        .update(&mut cx, |this, _, cx| {
            if let Some(path) = std::env::var_os("OPENCR_JPEG") {
                this.open_path(path.into(), cx);
            } else {
                this.viewport.update(cx, |v, cx| {
                    v.pretend_image([3000, 2000]);
                    cx.notify();
                });
            }
        })
        .unwrap();
    cx.simulate_resize(size(px(1350.0), px(850.0)));
    cx.run_until_parked();
    let photo = |cx: &mut VisualTestContext| {
        window
            .update(cx, |this, _, cx| {
                let v = this.viewport.read(cx);
                Bounds::from_corners(v.window_point([0., 0.]).unwrap(), v.window_point([1., 1.]).unwrap())
            })
            .unwrap()
    };
    let before = photo(&mut cx);
    click(&mut cx, "tool-compare");
    let divider = cx.debug_bounds("compare-divider").unwrap();
    assert!((divider.size.height - before.size.height).abs() < px(1.), "{divider:?} {before:?}");
    assert!((divider.center().x - before.center().x).abs() < px(1.));
    let from = divider.center();
    let to = from + gpui::point(px(90.), px(20.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(from + gpui::point(px(8.), px(0.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let moved = cx.debug_bounds("compare-divider").unwrap();
    assert!((moved.center().x - to.x).abs() < px(1.), "{moved:?} {to:?}");
    assert_eq!(before, photo(&mut cx));
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    let nudged = cx.debug_bounds("compare-divider").unwrap().center().x;
    assert!(nudged > moved.center().x);
    let fraction = (nudged - before.left()).as_f32() / before.size.width.as_f32();
    cx.simulate_event(gpui::ScrollEvent {
        position: before.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(200.0))),
        ..Default::default()
    });
    cx.run_until_parked();
    let zoomed = photo(&mut cx);
    assert!(zoomed.size.width > before.size.width);
    let visible = zoomed.intersect(&cx.debug_bounds("photo").unwrap());
    let line = cx.debug_bounds("compare-divider").unwrap();
    assert!((line.center().x - visible.left() - visible.size.width * fraction).abs() < px(2.0));
    assert!((line.size.height - visible.size.height).abs() < px(1.0));
    click(&mut cx, "tool-compare");
    assert!(cx.debug_bounds("compare-divider").is_none());
    assert_eq!(zoomed, photo(&mut cx));
}

#[test]
fn levels_handles_edit_the_curve_and_reset_without_moving_the_photo() {
    use opencr_core::engine::levels::{Handle, Levels};
    let (app, window) = start();
    let mut cx = visual(&app, window);
    window
        .update(&mut cx, |this, _, cx| {
            if let Some(path) = std::env::var_os("OPENCR_JPEG") {
                this.open_path(path.into(), cx);
            } else {
                this.viewport.update(cx, |v, cx| {
                    v.pretend_image([1600, 900]);
                    cx.notify();
                });
            }
        })
        .unwrap();
    cx.run_until_parked();
    let photo = cx.debug_bounds("photo").unwrap();
    let graph = cx.debug_bounds("levels-graph").unwrap();
    let state = |cx: &mut VisualTestContext| window.update(cx, |this, _, cx| this.viewport.read(cx).levels()).unwrap();
    assert!(graph.size.width > px(210.) && graph.size.height > px(210.), "{graph:?}");
    let drag = |cx: &mut VisualTestContext, id, x, y| {
        let from = cx.debug_bounds(id).unwrap().center();
        let to = from + gpui::point(px(x), px(y));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(from + gpui::point(px(6.), px(0.)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    let low = cx.debug_bounds("levels-low").unwrap().center();
    assert!(
        (low.x - graph.left()).abs() < px(1.) && (low.y - graph.bottom()).abs() < px(1.),
        "{low:?} {graph:?}"
    );
    drag(&mut cx, "levels-black", 30., 0.);
    assert!(state(&mut cx).point(Handle::Black)[0] > 0.09, "{:?}", state(&mut cx));
    let edited = state(&mut cx);
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert_eq!(state(&mut cx), Levels::default());
    click(&mut cx, "redo");
    assert_eq!(state(&mut cx), edited);
    drag(&mut cx, "levels-high", -30., 0.);
    assert!(state(&mut cx).point(Handle::White)[0] < 0.91);
    drag(&mut cx, "levels-shadows", 0., -22.);
    assert!(state(&mut cx).point(Handle::Shadows)[1] > 0.3);
    drag(&mut cx, "levels-highlights", 0., 22.);
    assert!(state(&mut cx).point(Handle::Highlights)[1] < 0.7);
    drag(&mut cx, "levels-middle", 24., 0.);
    assert!(state(&mut cx).point(Handle::Middle)[0] > 0.55);
    click(&mut cx, "levels-reset");
    assert_eq!(state(&mut cx), Levels::default());
    assert_eq!(cx.debug_bounds("photo").unwrap(), photo);
}

#[test]
fn basic_sliders_edit_the_photo_and_reset_independently_of_levels() {
    use opencr_core::engine::levels::Handle;
    let (app, window) = start();
    let mut cx = visual(&app, window);
    window
        .update(&mut cx, |this, _, cx| {
            this.viewport.update(cx, |v, cx| {
                v.pretend_image([1600, 900]);
                let mut levels = v.levels();
                levels.move_to(Handle::Black, 0.1);
                v.set_levels(levels, cx);
            });
        })
        .unwrap();
    cx.run_until_parked();
    let state = |cx: &mut VisualTestContext| window.update(cx, |this, _, cx| this.viewport.read(cx).levels()).unwrap();
    let original = state(&mut cx);
    for id in [
        "basic-brightness",
        "basic-whites",
        "basic-highlights",
        "basic-midtones",
        "basic-shadows",
        "basic-blacks",
    ] {
        let bounds = cx.debug_bounds(id).unwrap();
        let target = bounds.center() + gpui::point(bounds.size.width * 0.25, px(0.));
        cx.simulate_click(target, Modifiers::default());
        cx.run_until_parked();
    }
    let edited = state(&mut cx);
    let basic = edited.basic();
    assert!(
        basic.brightness > 0
            && basic.highlights > 0
            && basic.midtones > 0
            && basic.shadows > 0
            && basic.whites > 0
            && basic.blacks > 0,
        "{basic:?}"
    );
    assert_eq!(edited.reset_handles().basic(), basic);
    click(&mut cx, "basic-toggle");
    assert!(cx.debug_bounds("basic-brightness").is_none());
    click(&mut cx, "basic-toggle");
    assert_eq!(state(&mut cx), edited);
    let panel = cx.debug_bounds("panel-adjustments").unwrap();
    for id in ["contrast", "soft-contrast", "hard-contrast", "amplify-whites", "amplify-blacks"] {
        let bounds = cx.debug_bounds(id).unwrap();
        assert!(panel.contains(&bounds.bottom_right()), "{id} {bounds:?}");
        let target = bounds.center() - gpui::point(bounds.size.width * 0.25, px(0.));
        cx.simulate_click(target, Modifiers::default());
        cx.run_until_parked();
    }
    let contrast = state(&mut cx).basic().contrast;
    assert!(
        contrast.amount < 0
            && contrast.soft < 0
            && contrast.hard < 0
            && contrast.amplify_whites < 0
            && contrast.amplify_blacks < 0,
        "{contrast:?}"
    );
    click(&mut cx, "contrast-toggle");
    assert!(cx.debug_bounds("hard-contrast").is_none());
    assert!(cx.debug_bounds("basic-brightness").is_some());
    click(&mut cx, "contrast-toggle");
    click(&mut cx, "basic-reset");
    assert_eq!(state(&mut cx).basic().contrast, contrast);
    click(&mut cx, "contrast-reset");
    assert_eq!(state(&mut cx), original);
}

fn gradient_workspace(app: &TestAppContext, window: WindowHandle<Workspace>) -> VisualTestContext {
    let mut cx = visual(app, window);
    window
        .update(&mut cx, |this, _, cx| {
            this.viewport.update(cx, |v, cx| {
                v.pretend_image([1200, 800]);
                cx.notify();
            })
        })
        .unwrap();
    cx.simulate_resize(size(px(1350.), px(850.)));
    cx.run_until_parked();
    click(&mut cx, "tool-mask");
    cx
}

#[test]
fn linear_mask_can_be_drawn_inverted_and_removed() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add");
    let [a, b] = window
        .update(&mut cx, |this, _, cx| {
            [[0.3, 0.5], [0.7, 0.5]].map(|p| this.viewport.read(cx).window_point(p).unwrap())
        })
        .unwrap();
    cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(b, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(b, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let state = |cx: &mut VisualTestContext| {
        window
            .update(cx, |this, _, cx| {
                let v = this.viewport.read(cx);
                (v.adjustments().gradient_mask, v.editing_gradient())
            })
            .unwrap()
    };
    let endpoints = |mask: opencr_core::engine::gradient::GradientMask| {
        let opencr_core::engine::gradient::Shape::Linear { full, clear } = mask.shape else {
            panic!("expected linear gradient")
        };
        (full, clear)
    };
    let drawn = state(&mut cx).0.unwrap();
    click(&mut cx, "undo");
    assert_eq!(state(&mut cx), (Some(Default::default()), true));
    click(&mut cx, "redo");
    assert_eq!(state(&mut cx), (Some(drawn), true));
    let (full, clear) = endpoints(drawn);
    assert!((full[0] - 0.3).abs() < 0.01 && (clear[0] - 0.7).abs() < 0.01, "{drawn:?}");
    click(&mut cx, "mask-hide");
    assert_eq!(state(&mut cx), (Some(drawn), true));
    assert!(cx.debug_bounds("mask-show").is_some());
    let moved = a + gpui::point(px(0.), px(40.));
    cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(moved, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(moved, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert!(endpoints(state(&mut cx).0.unwrap()).0[1] > 0.5);
    assert!(cx.debug_bounds("mask-exposure").is_none());
    let slider = cx.debug_bounds("basic-brightness").unwrap();
    cx.simulate_click(slider.center() + gpui::point(slider.size.width * 0.25, px(0.)), Modifiers::default());
    cx.run_until_parked();
    assert!(state(&mut cx).0.unwrap().basic.brightness > 0);
    let adjusted = state(&mut cx);
    click(&mut cx, "mask-show");
    assert_eq!(state(&mut cx), adjusted);
    assert!(cx.debug_bounds("mask-hide").is_some());
    click(&mut cx, "mask-invert");
    let inverted = state(&mut cx).0.unwrap();
    assert!(inverted.inverted);
    assert_eq!(inverted.shape, adjusted.0.unwrap().shape);
    click(&mut cx, "mask-invert");
    assert_eq!(state(&mut cx), adjusted);
    click(&mut cx, "mask-done");
    assert!(!state(&mut cx).1);
    click(&mut cx, "mask-show");
    assert!(!state(&mut cx).1);
    click(&mut cx, "mask-hide");
    click(&mut cx, "mask-edit");
    assert!(state(&mut cx).1);
    click(&mut cx, "mask-remove");
    assert_eq!(state(&mut cx), (None, false));
}

#[test]
fn mask_picker_has_full_width_rows_with_visible_names() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let panel = cx.debug_bounds("panel-masks").unwrap();
    for (id, name, plus) in [
        ("mask-add", "mask-add-name", "mask-add-plus"),
        ("mask-add-radial", "mask-add-radial-name", "mask-add-radial-plus"),
    ] {
        let row = cx.debug_bounds(id).unwrap();
        assert!(row.size.width >= panel.size.width - px(28.), "{id} {row:?}");
        let name = cx.debug_bounds(name).unwrap();
        let plus = cx.debug_bounds(plus).unwrap();
        assert!(name.size.width > px(60.) && name.right() < plus.left());
        assert!(row.contains(&name.origin) && row.contains(&plus.bottom_right()));
    }
    click(&mut cx, "mask-add-name");
    assert!(cx.debug_bounds("mask-thumbnail").is_some());
    assert!(cx.debug_bounds("mask-hide").unwrap().size.width < px(45.));
    click(&mut cx, "mask-remove");
    click(&mut cx, "mask-add-radial-plus");
    assert!(cx.debug_bounds("mask-rotation").is_none());
    click(&mut cx, "mask-details");
    assert!(cx.debug_bounds("mask-rotation").is_some());
    click(&mut cx, "mask-hide");
    assert!(cx.debug_bounds("mask-remove").unwrap().right() <= cx.debug_bounds("mask-card").unwrap().right() - px(6.));
}

#[test]
fn mask_card_fits_the_panel_and_returns_to_the_picker() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add-radial");
    let panel = cx.debug_bounds("panel-masks").unwrap();
    let card = cx.debug_bounds("mask-card").unwrap();
    assert!(card.size.height <= px(80.));
    assert!(cx.debug_bounds("mask-feather").is_none());
    click(&mut cx, "mask-details");
    assert!(cx.debug_bounds("mask-feather").is_some());
    window
        .update(&mut cx, |this, _, cx| {
            use opencr_core::editor::{Edit, MaskEdit};
            this.viewport.update(cx, |v, cx| v.apply_edit(Edit::Mask(MaskEdit::Feather(1.)), cx));
        })
        .unwrap();
    cx.run_until_parked();
    click(&mut cx, "mask-details");
    assert!(cx.debug_bounds("mask-rotation").is_none());
    for id in ["mask-thumbnail", "mask-done", "mask-invert", "mask-hide", "mask-remove", "mask-details"] {
        let bounds = cx.debug_bounds(id).unwrap();
        assert!(bounds.right() <= card.right() - px(6.), "{id} {bounds:?} {card:?}");
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.), "{id}");
        assert!(panel.contains(&bounds.origin) && panel.contains(&bounds.bottom_right()), "{id} {bounds:?}");
    }
    click(&mut cx, "mask-done");
    assert!(cx.debug_bounds("mask-thumbnail").is_some());
    click(&mut cx, "mask-remove");
    assert!(cx.debug_bounds("mask-thumbnail").is_none());
    assert!(cx.debug_bounds("mask-add").is_some() && cx.debug_bounds("mask-add-radial").is_some());
}

#[test]
fn radial_mask_edits_geometry_and_keeps_adjustments_when_inverted() {
    use opencr_core::engine::gradient::Shape;
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add-radial");
    click(&mut cx, "mask-details");
    let state = |cx: &mut VisualTestContext| {
        window
            .update(cx, |this, _, cx| {
                let mask = this.viewport.read(cx).adjustments().gradient_mask.unwrap();
                let Shape::Radial(e) = mask.shape else {
                    panic!("expected radial gradient")
                };
                (e, mask.basic, mask.inverted)
            })
            .unwrap()
    };
    let drag = |cx: &mut VisualTestContext, from, to| {
        let [a, b] = window
            .update(cx, |this, _, cx| [from, to].map(|p| this.viewport.read(cx).window_point(p).unwrap()))
            .unwrap();
        cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(b, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(b, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    drag(&mut cx, [0.35, 0.4], [0.55, 0.55]);
    let (drawn, _, _) = state(&mut cx);
    assert!((drawn.center[0] - 0.35).abs() < 0.01 && (drawn.radii[1] - 0.15).abs() < 0.01, "{drawn:?}");
    click(&mut cx, "mask-hide");
    drag(&mut cx, [0.35, 0.4], [0.5, 0.5]);
    drag(&mut cx, [0.7, 0.5], [0.8, 0.5]);
    let (moved, _, _) = state(&mut cx);
    assert!((moved.center[1] - 0.5).abs() < 0.01 && (moved.radii[0] - 0.3).abs() < 0.01, "{moved:?}");
    for id in ["mask-feather", "mask-rotation", "basic-brightness"] {
        let slider = cx.debug_bounds(id).unwrap();
        cx.simulate_click(slider.center() + gpui::point(slider.size.width * 0.25, px(0.)), Modifiers::default());
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("mask-exposure").is_none());
    let (e, basic, _) = state(&mut cx);
    assert!(e.angle > 0. && e.feather > 0.5, "{e:?}");
    assert!(basic.brightness > 0);
    click(&mut cx, "mask-invert");
    assert_eq!(state(&mut cx), (e, basic, true));
    click(&mut cx, "mask-done");
    click(&mut cx, "mask-remove");
    click(&mut cx, "mask-add");
    assert!(cx.debug_bounds("mask-rotation").is_none());
    click(&mut cx, "mask-invert");
    window
        .update(&mut cx, |this, _, cx| assert!(this.viewport.read(cx).adjustments().gradient_mask.unwrap().inverted))
        .unwrap();
}

#[test]
fn gradient_editing_locks_the_photo_until_done() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add-radial");
    let corners = |cx: &mut VisualTestContext| {
        window
            .update(cx, |this, _, cx| [[0., 0.], [1., 1.]].map(|p| this.viewport.read(cx).window_point(p).unwrap()))
            .unwrap()
    };
    let before = corners(&mut cx);
    let position = cx.debug_bounds("photo").unwrap().center();
    let zoom = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(100.))),
            ..Default::default()
        });
        cx.run_until_parked();
    };
    zoom(&mut cx);
    assert_eq!(corners(&mut cx), before);
    click(&mut cx, "mask-hide");
    zoom(&mut cx);
    assert_eq!(corners(&mut cx), before);
    click(&mut cx, "mask-done");
    zoom(&mut cx);
    assert_ne!(corners(&mut cx), before);
}

#[test]
fn gradient_overlay_hides_on_tone_adjustments() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add-radial");
    click(&mut cx, "mask-details");
    for id in ["mask-feather", "mask-rotation", "basic-brightness", "contrast"] {
        let slider = cx.debug_bounds(id).unwrap();
        cx.simulate_click(slider.center() + gpui::point(slider.size.width * 0.25, px(0.)), Modifiers::default());
        cx.run_until_parked();
        if matches!(id, "mask-feather" | "mask-rotation") {
            assert!(cx.debug_bounds("mask-hide").is_some());
        } else {
            assert!(cx.debug_bounds("mask-show").is_some(), "{id} should hide the overlay");
            assert!(cx.debug_bounds("mask-done").is_some());
            click(&mut cx, "mask-show");
        }
    }
}

#[test]
fn gradient_overlay_returns_only_after_the_last_adjustment() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add");
    let adjust = |cx: &mut VisualTestContext, id| {
        let slider = cx.debug_bounds(id).unwrap();
        cx.simulate_click(slider.center() + gpui::point(slider.size.width * 0.25, px(0.)), Modifiers::default());
        cx.run_until_parked();
    };
    let wait = |cx: &mut VisualTestContext, ms| {
        app.executor().advance_clock(std::time::Duration::from_millis(ms));
        cx.run_until_parked();
    };
    adjust(&mut cx, "basic-blacks");
    wait(&mut cx, 300);
    adjust(&mut cx, "basic-brightness");
    wait(&mut cx, 300);
    assert!(cx.debug_bounds("mask-show").is_some(), "the latest change restarts the delay");
    wait(&mut cx, 250);
    assert!(cx.debug_bounds("mask-hide").is_some(), "the overlay should return");
    click(&mut cx, "mask-hide");
    adjust(&mut cx, "contrast");
    wait(&mut cx, 600);
    assert!(cx.debug_bounds("mask-show").is_some(), "respect manual hide");
    click(&mut cx, "mask-show");
    adjust(&mut cx, "basic-whites");
    click(&mut cx, "mask-done");
    wait(&mut cx, 600);
    assert!(cx.debug_bounds("mask-show").is_some(), "Done cancels restoration");
}

#[test]
fn brightness_during_linear_edit_leaves_global_settings_alone() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let global = |cx: &mut VisualTestContext| window.update(cx, |this, _, cx| this.viewport.read(cx).levels()).unwrap();
    let before = global(&mut cx);
    click(&mut cx, "mask-add");
    let toggle_masks = |cx: &mut VisualTestContext| {
        window
            .update(cx, |this, _, cx| {
                this.change(cx, |layout| layout.toggle_collapsed(PanelId::Masks));
            })
            .unwrap();
        cx.run_until_parked();
    };
    toggle_masks(&mut cx);
    toggle_masks(&mut cx);
    let slider = cx.debug_bounds("basic-brightness").unwrap();
    cx.simulate_click(slider.center() + gpui::point(slider.size.width * 0.25, px(0.)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(global(&mut cx), before, "masked brightness changed the whole photo");
    let active =
        |cx: &mut VisualTestContext| window.update(cx, |this, _, cx| this.viewport.read(cx).active_basic()).unwrap();
    let masked = active(&mut cx);
    assert_eq!(masked.brightness, 50);

    use opencr_core::editor::{ContextId, Edit, Field, Session, Target};
    let mut script = Session::default();
    let client = ContextId(0);
    script.replace_mask(client, Some(Default::default())).unwrap();
    script.select(client, Target::Gradient).unwrap();
    script.activate(client, Some(Tool::Gradient)).unwrap();
    let command = script.snapshot(client).command(Edit::Set(Field::Brightness, 50));
    let expected = script.apply(client, command).unwrap();
    let desktop = window.update(&mut cx, |this, _, cx| this.viewport.read(cx).editor_snapshot()).unwrap();
    assert_eq!(desktop, expected);
    click(&mut cx, "mask-done");
    assert_eq!(active(&mut cx), before.basic());
    let slider = cx.debug_bounds("basic-brightness").unwrap();
    cx.simulate_click(slider.center() - gpui::point(slider.size.width * 0.25, px(0.)), Modifiers::default());
    cx.run_until_parked();
    let changed = global(&mut cx);
    assert!(changed.basic().brightness < 0);
    click(&mut cx, "mask-edit");
    assert_eq!(active(&mut cx), masked);
    click(&mut cx, "basic-reset");
    assert_eq!(active(&mut cx), Default::default());
    assert_eq!(global(&mut cx), changed);
}

#[test]
fn slider_drag_is_one_cancellable_history_entry() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add");
    let state =
        |cx: &mut VisualTestContext| window.update(cx, |this, _, cx| this.viewport.read(cx).editor_snapshot()).unwrap();
    let before = state(&mut cx);
    let bounds = cx.debug_bounds("basic-brightness").unwrap();
    let start = bounds.center() + gpui::point(px(18.), px(0.));
    let end = start + gpui::point(px(18.), px(0.));
    let drag = |cx: &mut VisualTestContext| {
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(start + gpui::point(px(7.), px(0.)), MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    drag(&mut cx);
    assert!(state(&mut cx).draft.unwrap().updates >= 2);
    assert_eq!(state(&mut cx).revision, before.revision);
    assert_eq!(state(&mut cx).committed.mask, before.committed.mask);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_move(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(state(&mut cx), before);
    drag(&mut cx);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let edited = state(&mut cx);
    assert_eq!(edited.revision, before.revision + 1);
    assert!(edited.basic().brightness > 0);
    click(&mut cx, "undo");
    assert_eq!(state(&mut cx).committed.mask, before.committed.mask);
    cx.simulate_keystrokes("cmd-shift-z");
    cx.run_until_parked();
    assert_eq!(state(&mut cx).committed.mask, edited.committed.mask);
}

#[test]
fn lost_capture_discards_the_mask_preview_and_releases_the_writer() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add-radial");
    click(&mut cx, "mask-details");
    let state =
        |cx: &mut VisualTestContext| window.update(cx, |this, _, cx| this.viewport.read(cx).editor_snapshot()).unwrap();
    let start = state(&mut cx);
    let slider = cx.debug_bounds("mask-feather").unwrap();
    let point = slider.center() + gpui::point(px(22.), px(0.));
    cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_ne!(state(&mut cx).draft.unwrap().document, start.committed);
    cx.simulate_mouse_move(slider.center(), None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(state(&mut cx), start);
    click(&mut cx, "mask-invert");
    assert!(state(&mut cx).committed.mask.unwrap().inverted);
}

#[test]
fn remote_client_observes_luma_undoes_once_and_expires_without_input() {
    use opencr_core::editor::{
        Direction, Field, Target,
        clients::{Action, ClientId, CommandId, Filter, Grants, LEASE, WaitFor},
    };

    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let (remote, subscription, ready) = viewport.update(&mut cx, |v, cx| {
        v.with_editor(cx, |host| {
            let key = host.connect(ClientId(42), Grants { edit: true, ..Default::default() });
            let mut client = host.client(key).unwrap();
            let initial = client.observe(Filter::Document).unwrap();
            let ready = client.wait(WaitFor::Revision(initial.view.snapshot.revision + 1), LEASE).unwrap();
            (key, initial.subscription, ready)
        })
        .unwrap()
    });
    let bounds = cx.debug_bounds("basic-brightness").unwrap();
    cx.simulate_click(bounds.center() + gpui::point(bounds.size.width * 0.25, px(0.)), Modifiers::default());
    cx.run_until_parked();
    let committed = ready.try_recv().unwrap().unwrap();
    viewport.update(&mut cx, |v, cx| {
        v.with_editor(cx, |host| {
            let mut client = host.client(remote).unwrap();
            let view = client.query();
            assert_eq!(view.snapshot.basic().brightness, 50);
            let events = std::iter::from_fn(|| client.poll(subscription).unwrap()).collect::<Vec<_>>();
            assert_eq!(events.last().unwrap().sequence, committed.sequence);
            let undo = view.command(CommandId(1), Action::History(Direction::Undo));
            let receipt = client.execute(undo.clone()).unwrap();
            assert_eq!(client.execute(undo), Ok(receipt));
            client.run(Action::Begin { target: Target::Photo, field: Field::Whites }).unwrap();
        })
        .unwrap();
        assert_eq!(v.levels().basic().brightness, 0);
        assert!(v.editor_snapshot().draft.is_some());
    });
    cx.run_until_parked();
    app.executor().advance_clock(LEASE);
    cx.run_until_parked();
    viewport.update(&mut cx, |v, _| assert!(v.editor_snapshot().draft.is_none()));
    click(&mut cx, "redo");
    viewport.update(&mut cx, |v, _| assert_eq!(v.levels().basic().brightness, 50));
}

#[test]
fn closing_the_window_requires_current_discard_consent() {
    use opencr_core::editor::{Edit, Field};
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let view = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let edit = |cx: &mut VisualTestContext, n| {
        view.update(cx, |v, cx| v.apply_edit(Edit::Set(Field::Brightness, n), cx));
    };
    let close = |cx: &mut VisualTestContext| {
        window.update(cx, |_, window, cx| window.request_close(cx)).unwrap();
        cx.run_until_parked();
    };
    edit(&mut cx, 20);
    close(&mut cx);
    assert!(app.has_pending_prompt());
    app.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(view.update(&mut cx, |v, _| v.active_basic().brightness), 20);
    close(&mut cx);
    edit(&mut cx, 40);
    app.simulate_prompt_answer("Discard");
    cx.run_until_parked();
    assert!(app.has_pending_prompt());
    assert_eq!(app.windows().len(), 1);
    app.simulate_prompt_answer("Discard");
    app.run_until_parked();
    assert!(app.windows().is_empty());
}

#[test]
fn closing_the_window_waits_for_an_accepted_write() {
    use opencr_core::editor::{
        Lifecycle,
        operations::{Completion, Destination, Work},
    };
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let view = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let job = view.update(&mut cx, |v, cx| {
        v.with_editor(cx, |host| {
            host.transition(|session| {
                let id = session.request(opencr_core::editor::ContextId(0), Work::Save(Destination(12))).unwrap();
                let job = session.dispatch(id).unwrap();
                assert!(session.begin_write(job.attempt));
                job
            })
        })
        .unwrap()
    });
    window.update(&mut cx, |_, window, cx| window.request_close(cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(app.windows().len(), 1);
    view.update(&mut cx, |v, cx| {
        assert_eq!(v.editor_snapshot().lifecycle, Lifecycle::Closing);
        v.with_editor(cx, |host| host.transition(|s| s.complete(job.attempt, Completion::Written))).unwrap();
    });
    app.run_until_parked();
    assert!(app.windows().is_empty());
}

#[test]
fn startup_masks_keep_edits_and_order_across_selection_removal_and_undo() {
    let (app, window) = start_with_examples(true);
    let mut cx = visual(&app, window);
    let panel = cx.debug_bounds("panel-masks").unwrap();
    for id in ["mask-select-0", "mask-select-1", "mask-select-2"] {
        assert!(panel.contains(&cx.debug_bounds(id).unwrap().center()));
    }
    window
        .update(&mut cx, |this, _, cx| {
            this.viewport.update(cx, |v, cx| {
                v.pretend_image([1200, 800]);
                cx.notify()
            })
        })
        .unwrap();
    cx.run_until_parked();
    let state =
        |cx: &mut VisualTestContext| window.update(cx, |this, _, cx| this.viewport.read(cx).editor_snapshot()).unwrap();
    let masks = |cx: &mut VisualTestContext| {
        let doc = state(cx).committed;
        doc.layers.ordered(doc.mask)
    };
    let initial = masks(&mut cx);
    assert_eq!(initial, masks::examples());
    click(&mut cx, "mask-select-1");
    assert!(!state(&mut cx).modified && state(&mut cx).undo.is_none());
    click(&mut cx, "mask-invert");
    click(&mut cx, "mask-select-2");
    click(&mut cx, "mask-details");
    assert!(panel.contains(&cx.debug_bounds("mask-rotation").unwrap().bottom_right()));
    let slider = cx.debug_bounds("mask-feather").unwrap();
    cx.simulate_click(slider.center() - gpui::point(px(22.), px(0.)), Modifiers::default());
    cx.run_until_parked();
    let edited = masks(&mut cx);
    assert_eq!(edited[0], initial[0]);
    assert!(edited[1].unwrap().inverted);
    assert_ne!(edited[2], initial[2]);
    click(&mut cx, "mask-select-0");
    click(&mut cx, "mask-done");
    click(&mut cx, "mask-select-1");
    assert_eq!(masks(&mut cx), edited);
    click(&mut cx, "mask-remove");
    assert_eq!(masks(&mut cx), [edited[0], None, edited[2]]);
    click(&mut cx, "undo");
    assert_eq!(masks(&mut cx), edited);
    click(&mut cx, "redo");
    click(&mut cx, "mask-more-linear");
    assert_eq!(masks(&mut cx), [edited[0], initial[1], edited[2]]);
}
