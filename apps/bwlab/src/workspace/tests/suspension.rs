use super::*;
use opencr_core::editor::InputRoute;

fn space(cx: &mut VisualTestContext, down: bool) {
    let keystroke = gpui::Keystroke::parse("space").unwrap();
    if down {
        cx.simulate_event(gpui::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false });
    } else {
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }
    cx.run_until_parked();
}

#[test]
fn temporary_pan_resumes_the_same_gradient_and_commits_one_change() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add");
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let state = |cx: &mut VisualTestContext| viewport.read_with(cx, |v, _| v.editor_snapshot());
    let before = state(&mut cx);
    let [a, b] = viewport.read_with(&cx, |v, _| [[0.35, 0.4], [0.6, 0.55]].map(|p| v.window_point(p).unwrap()));
    cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(b, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let draft = state(&mut cx).draft.unwrap();
    assert_ne!(draft.document, before.committed);
    space(&mut cx, true);
    assert!(state(&mut cx).draft.unwrap().suspended);
    assert_eq!(state(&mut cx).active_tool, Some(Tool::Gradient));
    assert_eq!(state(&mut cx).input_route, InputRoute::TemporaryPan);
    let delta = gpui::point(px(34.), px(-20.));
    cx.simulate_mouse_move(b + delta, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(state(&mut cx).draft.unwrap().document, draft.document);
    let moved = viewport.read_with(&cx, |v, _| v.window_point([0.6, 0.55]).unwrap());
    assert!((moved.x - b.x - delta.x).abs() < px(0.01));
    assert!((moved.y - b.y - delta.y).abs() < px(0.01));
    space(&mut cx, false);
    assert_eq!(state(&mut cx).draft, Some(draft));
    assert_eq!(state(&mut cx).input_route, InputRoute::Tool(Tool::Gradient));
    let end = b + delta + gpui::point(px(30.), px(0.));
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let after = state(&mut cx);
    assert!(after.draft.is_none());
    assert_eq!(after.revision, before.revision + 1);
    assert_ne!(after.committed, draft.document);
    assert_eq!(after.target, before.target);
    click(&mut cx, "undo");
    assert_eq!(state(&mut cx).committed, before.committed);
}

#[test]
fn suspended_slider_releases_once_or_cancels_on_escape_and_capture_loss() {
    for exit in ["release", "escape", "lost", "deactivate"] {
        let (app, window) = start();
        let mut cx = gradient_workspace(&app, window);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
        let state = |cx: &mut VisualTestContext| viewport.read_with(cx, |v, _| v.editor_snapshot());
        let before = state(&mut cx);
        let at = cx.debug_bounds("basic-brightness").unwrap().center() + gpui::point(px(22.), px(0.));
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        let draft = state(&mut cx).draft.unwrap();
        space(&mut cx, true);
        let moved = at + gpui::point(px(41.), px(0.));
        cx.simulate_mouse_move(moved, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(state(&mut cx).draft.unwrap().suspended);
        assert_eq!(state(&mut cx).draft.unwrap().document, draft.document);
        match exit {
            "escape" => cx.simulate_keystrokes("escape"),
            "lost" => cx.simulate_mouse_move(moved, None, Modifiers::default()),
            "deactivate" => cx.deactivate_window(),
            _ => {}
        }
        cx.simulate_mouse_up(moved, MouseButton::Left, Modifiers::default());
        space(&mut cx, false);
        let after = state(&mut cx);
        if exit == "release" {
            assert_eq!(after.revision, before.revision + 1);
            assert_eq!(after.committed, draft.document);
            assert!(after.draft.is_none());
        } else {
            assert_eq!(after, before);
        }
    }
}

#[test]
fn levels_drag_keeps_capture_and_its_writer_during_temporary_pan() {
    use opencr_core::editor::{
        Edit, Field, Rejection, Target,
        clients::{Action, ClientId, Error, Grants},
    };
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let state = |cx: &mut VisualTestContext| viewport.read_with(cx, |v, _| v.editor_snapshot());
    let start = cx.debug_bounds("levels-black").unwrap().center();
    let at = start + gpui::point(px(30.), px(0.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(start + gpui::point(px(6.), px(0.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let draft = state(&mut cx).draft.unwrap();
    assert_eq!(draft.tool, Tool::Levels);
    space(&mut cx, true);
    let moved = at + gpui::point(px(20.), px(10.));
    cx.simulate_mouse_move(moved, MouseButton::Left, Modifiers::default());
    space(&mut cx, true);
    assert!(state(&mut cx).draft.unwrap().suspended);
    viewport.update(&mut cx, |v, cx| {
        v.with_editor(cx, |host| {
            let key = host.connect(ClientId(1), Grants { edit: true, ..Default::default() });
            let action = Action::Batch { target: Target::Photo, edits: vec![Edit::Set(Field::Whites, 9)] };
            assert_eq!(host.client(key).unwrap().run(action), Err(Error::Batch(0, Rejection::EditInProgress)));
        })
        .unwrap();
    });
    space(&mut cx, false);
    assert_eq!(state(&mut cx).draft, Some(draft));
    let end = moved + gpui::point(px(12.), px(0.));
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let after = state(&mut cx);
    assert_eq!(after.revision, 1);
    assert_ne!(after.committed, draft.document);
    assert!(after.draft.is_none());
}

#[test]
fn disconnect_while_panning_discards_the_mask_preview_and_late_space_release() {
    use opencr_core::editor::ContextId;
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add-radial");
    click(&mut cx, "mask-details");
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let start = cx.debug_bounds("mask-feather").unwrap().center() + gpui::point(px(22.), px(0.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    space(&mut cx, true);
    viewport.update(&mut cx, |v, cx| {
        let state = v.editor_snapshot();
        assert!(state.draft.unwrap().suspended);
        assert_ne!(v.adjustments().gradient_mask, state.committed.mask);
        v.with_editor(cx, |host| host.transition(|s| s.disconnect(ContextId(0)))).unwrap();
        assert_eq!(v.adjustments().gradient_mask, state.committed.mask);
        assert!(!v.editor_snapshot().busy);
        assert!(!v.end_temporary_pan(cx));
    });
    space(&mut cx, false);
    cx.simulate_mouse_move(start + gpui::point(px(20.), px(0.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(viewport.read_with(&cx, |v, _| v.editor_snapshot().revision), 1);
}

#[test]
fn desktop_pan_cannot_suspend_or_finish_another_clients_draft() {
    use opencr_core::editor::{
        Field, Target,
        clients::{Action, ClientId, Grants},
    };
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let (remote, id, camera) = viewport.update(&mut cx, |v, cx| {
        let (remote, id) = v
            .with_editor(cx, |host| {
                let key = host.connect(ClientId(1), Grants { edit: true, ..Default::default() });
                let action = Action::Begin { target: Target::Photo, field: Field::Brightness };
                (key, host.client(key).unwrap().run(action).unwrap().transaction.unwrap())
            })
            .unwrap();
        (remote, id, v.view_state().camera)
    });
    space(&mut cx, true);
    let at = cx.debug_bounds("photo").unwrap().center();
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    space(&mut cx, false);
    viewport.update(&mut cx, |v, cx| {
        assert_eq!(v.view_state().camera, camera);
        let draft = v.editor_snapshot().draft.unwrap();
        assert_eq!(draft.id, id);
        assert!(!draft.suspended);
        v.with_editor(cx, |host| host.client(remote).unwrap().run(Action::Cancel(id)).unwrap()).unwrap();
    });
}

#[test]
fn selecting_the_mask_alone_does_not_activate_gradient_handles() {
    use opencr_core::editor::{ContextId, Target};
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add");
    click(&mut cx, "mask-done");
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    viewport.update(&mut cx, |v, cx| {
        v.with_editor(cx, |host| host.transition(|s| s.select(ContextId(0), Target::Gradient)))
            .unwrap()
            .unwrap();
        assert!(v.targets_gradient());
        assert!(!v.editing_gradient());
        v.with_editor(cx, |host| {
            host.transition(|s| {
                s.select(ContextId(0), Target::Photo).unwrap();
                s.activate(ContextId(0), Some(Tool::Gradient)).unwrap();
            })
        })
        .unwrap();
        assert!(!v.targets_gradient());
        assert!(v.editing_gradient());
    });
}
