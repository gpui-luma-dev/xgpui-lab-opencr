use super::*;
use crate::editor::{
    Field, LevelEdit, MaskEdit,
    clients::{Action, ClientId, Error, Grants, LEASE, WaitFor},
};
use crate::engine::{gradient::GradientMask, levels::Handle};

fn setup() -> (gpui::TestAppContext, gpui::Entity<Viewport>) {
    let app = gpui::TestAppContext::single();
    let view = app.update(|cx| {
        cx.new(|_| {
            let mut v = Viewport::new(crate::theme::default_look());
            v.pretend_image([32, 32]);
            v
        })
    });
    (app, view)
}

fn remote(v: &mut Viewport, action: Action, cx: &mut Context<Viewport>) {
    v.with_editor(cx, |host| {
        let key = host.connect(ClientId(1), Grants { edit: true, ..Default::default() });
        host.client(key).unwrap().run(action).unwrap();
    })
    .unwrap();
}

#[test]
fn remote_mask_edit_preserves_desktop_original() {
    let (app, view) = setup();
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.toggle_original(cx);
            let before = v.view_state();
            remote(v, Action::Mask(MaskEdit::Create(GradientMask::default().shape)), cx);
            assert!(v.adjustments().gradient_mask.is_some());
            assert_eq!(v.view_state(), before);
            v.toggle_original(cx);
            assert!(v.shown_adjustments().gradient_mask.is_some());
        })
    });
}

#[test]
fn remote_edits_neither_pause_nor_clear_desktop_overlay() {
    let (app, view) = setup();
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.apply_edit(Edit::Mask(MaskEdit::Create(GradientMask::default().shape)), cx);
            v.edit_gradient(true, cx);
            remote(v, Action::Mask(MaskEdit::Exposure(1.)), cx);
            assert!(v.gradient_overlay_visible());
            v.edit_gradient(false, cx);
            v.set_gradient_overlay(true, cx);
            remote(v, Action::Levels(LevelEdit::Move(Handle::Black, 0.1)), cx);
            assert!(v.gradient_overlay_visible());
            remote(v, Action::Mask(MaskEdit::Remove), cx);
            assert!(!v.gradient_overlay_visible());
            remote(v, Action::History(Direction::Undo), cx);
            assert!(v.gradient_overlay_visible());
        })
    });
}

#[test]
fn desktop_edit_releases_an_expired_remote_writer_before_a_delayed_tick() {
    let (app, view) = setup();
    app.update(|cx| {
        view.update(cx, |v, cx| {
            remote(v, Action::BeginLevels, cx);
            // Keep the timer callback from running before the next desktop input.
            v.editor_timer = None;
        })
    });
    app.executor().advance_clock(LEASE);
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.apply_edit(Edit::Set(Field::Brightness, 42), cx);
            assert_eq!(v.active_basic().brightness, 42);
            assert!(!v.editor_snapshot().busy);
        })
    });
}

#[test]
fn desktop_undo_cannot_satisfy_an_expired_revision_wait() {
    let (app, view) = setup();
    let wait = app.update(|cx| {
        view.update(cx, |v, cx| {
            v.apply_edit(Edit::Set(Field::Brightness, 42), cx);
            let wait = v
                .with_editor(cx, |host| {
                    let key = host.connect(ClientId(1), Grants::default());
                    host.client(key).unwrap().wait(WaitFor::Revision(2), LEASE).unwrap()
                })
                .unwrap();
            v.editor_timer = None;
            wait
        })
    });
    app.executor().advance_clock(LEASE);
    app.update(|cx| {
        view.update(cx, |v, cx| {
            v.history(Direction::Undo, cx);
            assert_eq!(v.editor_snapshot().revision, 2);
        })
    });
    assert_eq!(wait.try_recv(), Ok(Err(Error::Timeout)));
}

#[test]
fn remote_mask_edit_preserves_a_local_hover_preview_until_dismissed() {
    let (app, view) = setup();
    app.update(|cx| {
        view.update(cx, |v, cx| {
            let preview = Adjustments { saturation: -1., ..v.adjustments() };
            v.set_preview(Some(preview), cx);
            remote(v, Action::Mask(MaskEdit::Create(GradientMask::default().shape)), cx);
            assert_eq!(v.preview(), Some(preview));
            v.set_preview(None, cx);
            assert!(v.shown_adjustments().gradient_mask.is_some());
        })
    });
}
