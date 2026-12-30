use super::*;
const A: ContextId = ContextId(1);
const B: ContextId = ContextId(2);

#[test]
fn targets_are_local_and_removal_reconciles_all_clients() {
    let mut session = Session::default();
    assert_eq!(session.select(A, Target::Gradient), Err(Rejection::MissingGradient));
    session.replace_mask(A, Some(GradientMask::default())).unwrap();
    session.select(A, Target::Gradient).unwrap();
    let change = session.snapshot(A).command(Edit::Set(Field::Brightness, 35));
    let result = session.apply(A, change).unwrap();
    assert_eq!(result.basic().brightness, 35);
    assert_eq!(session.snapshot(B).basic().brightness, 0);
    assert_eq!(session.snapshot(B).committed.mask, result.committed.mask);
    session.select(B, Target::Gradient).unwrap();
    session.replace_mask(A, None).unwrap();
    for client in [A, B] {
        assert_eq!(session.snapshot(client).target, Target::Photo);
    }
}

#[test]
fn availability_matches_execution_and_rejections_are_atomic() {
    let mut session = Session::default();
    session.replace_mask(A, Some(GradientMask::default())).unwrap();
    let photo = session.snapshot(A);
    session.select(A, Target::Gradient).unwrap();
    let selected = session.snapshot(A);
    for (command, reason) in [
        (photo.command(Edit::ResetContrast), Rejection::TargetChanged),
        (selected.command(Edit::Set(Field::Soft, -101)), Rejection::OutOfRange),
    ] {
        assert_eq!(selected.available(command), Err(reason));
        assert_eq!(session.apply(A, command), Err(reason));
        assert_eq!(session.snapshot(A), selected);
    }
    session.apply(B, photo.command(Edit::Set(Field::Blacks, 100))).unwrap();
    let stale = selected.command(Edit::ResetBrightness);
    let current = session.snapshot(A);
    assert_eq!(current.available(stale), Err(Rejection::StaleRevision));
    assert_eq!(session.apply(A, stale), Err(Rejection::StaleRevision));
    assert_eq!(session.snapshot(A), current);
}

#[test]
fn resets_are_independent_and_no_ops_preserve_revision() {
    let mut session = Session::default();
    let mut apply = |edit| session.apply(A, session.snapshot(A).command(edit)).unwrap();
    apply(Edit::Set(Field::Hard, -100));
    apply(Edit::Set(Field::Whites, 40));
    let reset = apply(Edit::ResetBrightness);
    assert_eq!(reset.basic().whites, 0);
    assert_eq!(reset.basic().contrast.hard, -100);
    assert_eq!(apply(Edit::ResetBrightness), reset);
    let clean = apply(Edit::ResetContrast);
    assert_eq!(clean.basic(), BasicAdjustments::default());
    assert_eq!(clean.revision, 4);
}

#[test]
fn draft_is_exclusive_and_only_the_captured_tool_can_finish() {
    let mut s = Session::default();
    s.replace_mask(A, Some(GradientMask::default())).unwrap();
    s.select(A, Target::Gradient).unwrap();
    let start = s.snapshot(A);
    let id = s.begin(A, start.revision, Tool::Basic(Field::Brightness)).unwrap();
    for value in 1..=10 {
        s.update(A, id, Update::Value(value)).unwrap();
    }
    let observer = s.snapshot(B);
    assert_eq!(observer.committed, start.committed);
    assert_eq!(observer.revision, start.revision);
    assert_eq!(observer.draft.unwrap().updates, 10);
    assert_eq!(observer.draft.unwrap().document.mask.unwrap().basic.brightness, 10);
    assert_eq!(s.select(A, Target::Photo), Err(Rejection::EditInProgress));
    s.select(B, Target::Photo).unwrap();
    assert_eq!(s.commit(B, id), Err(Rejection::WrongInteraction));
    assert_eq!(s.cancel(B, id), Err(Rejection::WrongInteraction));
    assert_eq!(s.update(A, id, Update::Levels(Levels::default())), Err(Rejection::WrongInteraction));
    assert_eq!(s.replace_mask(B, None), Err(Rejection::EditInProgress));
    assert_eq!(s.apply(B, observer.command(Edit::ResetContrast)), Err(Rejection::EditInProgress));
    assert_eq!(s.traverse(B, Direction::Undo, observer.revision), Err(Rejection::EditInProgress));
    s.suspend(A, id, true).unwrap();
    assert_eq!(s.update(A, id, Update::Value(60)), Err(Rejection::Suspended));
    assert_eq!(s.commit(A, id), Err(Rejection::Suspended));
    s.suspend(A, id, false).unwrap();
    s.commit(A, id).unwrap();
    let after = s.snapshot(B);
    assert_eq!(after.undo.unwrap().author, A);
    assert_eq!(after.revision, start.revision + 1);
    let undone = s.traverse(B, Direction::Undo, after.revision).unwrap();
    assert_eq!(undone.committed, start.committed);
    assert_eq!(undone.node, start.node);
    assert_eq!(s.snapshot(A).target, Target::Gradient);
    assert_eq!(s.traverse(B, Direction::Redo, after.revision), Err(Rejection::StaleRevision));
    let redone = s.traverse(A, Direction::Redo, undone.revision).unwrap();
    assert_eq!(redone.committed, after.committed);
    assert_eq!(redone.revision, after.revision + 2);
}

#[test]
fn cancelled_disconnected_and_unchanged_drafts_leave_no_history() {
    let mut s = Session::default();
    let before = s.snapshot(A);
    let tool = Tool::Basic(Field::Soft);
    let first = s.begin(A, 0, tool).unwrap();
    s.update(A, first, Update::Value(10)).unwrap();
    s.cancel(A, first).unwrap();
    let second = s.begin(A, 0, tool).unwrap();
    assert_eq!(s.cancel(A, first), Err(Rejection::WrongInteraction));
    s.update(A, second, Update::Value(40)).unwrap();
    s.suspend(A, second, true).unwrap();
    s.disconnect(A);
    let third = s.begin(B, 0, tool).unwrap();
    s.update(B, third, Update::Value(40)).unwrap();
    s.update(B, third, Update::Value(0)).unwrap();
    s.commit(B, third).unwrap();
    assert_eq!(s.snapshot(A), before);
}

#[test]
fn batches_are_atomic_and_save_points_follow_nodes_across_branches() {
    let mut s = Session::default();
    let initial = s.snapshot(A);
    let first = initial.command(Edit::Set(Field::Brightness, 21));
    let bad = initial.command(Edit::Set(Field::Hard, 101));
    assert_eq!(s.batch(A, &[first, bad]), Err((1, Rejection::OutOfRange)));
    assert_eq!(s.snapshot(A), initial);
    let saved = s.batch(A, &[first, initial.command(Edit::Set(Field::Soft, 33))]).unwrap();
    assert_eq!(saved.revision, 1);
    assert_eq!(saved.basic().contrast.soft, 33);
    assert_eq!(saved.basic().brightness, 21);
    let later = s.apply(A, saved.command(Edit::ResetBrightness)).unwrap();
    s.mark_saved(saved.node);
    assert!(s.snapshot(A).modified);
    let back = s.traverse(A, Direction::Undo, later.revision).unwrap();
    assert!(!back.modified);
    assert_eq!(back.node, saved.node);
    let same = s.apply(A, back.command(Edit::Set(Field::Brightness, 21))).unwrap();
    assert_eq!(same, back);
    let branch = s.apply(A, back.command(Edit::ResetContrast)).unwrap();
    assert!(branch.modified);
    assert_ne!(branch.node, later.node);
    assert_eq!(branch.redo, None);
}

#[test]
fn undo_mask_creation_reconciles_every_target_and_redo_leaves_tools_idle() {
    let mut s = Session::default();
    s.replace_mask(A, Some(GradientMask::default())).unwrap();
    for client in [A, B] {
        s.select(client, Target::Gradient).unwrap();
    }
    s.traverse(A, Direction::Undo, 1).unwrap();
    s.traverse(B, Direction::Redo, 2).unwrap();
    for client in [A, B] {
        assert_eq!(s.snapshot(client).target, Target::Photo);
        assert!(s.snapshot(client).committed.mask.is_some());
    }
}

#[test]
fn evicted_save_point_cannot_alias_a_new_node() {
    let mut s = Session::default();
    for i in 0..=MAX_HISTORY {
        let command = s.snapshot(A).command(Edit::Set(Field::Brightness, if i % 2 == 0 { 1 } else { 0 }));
        s.apply(A, command).unwrap();
    }
    for _ in 0..MAX_HISTORY {
        let current = s.snapshot(A);
        s.traverse(A, Direction::Undo, current.revision).unwrap();
    }
    let oldest = s.snapshot(A);
    assert!(oldest.modified);
    assert!(oldest.undo.is_none());
    assert!(oldest.redo.is_some());
}

fn invalid_masks() -> [GradientMask; 5] {
    use crate::engine::gradient::{Ellipse, Shape};
    let mut basic = BasicAdjustments { brightness: -101, ..Default::default() };
    let brightness = GradientMask { basic, ..Default::default() };
    basic.brightness = 0;
    basic.contrast.amplify_blacks = 101;
    [
        GradientMask { exposure: f32::NAN, ..Default::default() },
        GradientMask { exposure: 12., ..Default::default() },
        GradientMask { shape: Shape::Radial(Ellipse { radii: [0., 1.], ..Default::default() }), ..Default::default() },
        brightness,
        GradientMask { basic, ..Default::default() },
    ]
}

#[test]
fn whole_mask_replacement_rejects_invalid_values_without_history() {
    let mut session = Session::default();
    let before = session.snapshot(A);
    for mask in invalid_masks() {
        assert_eq!(session.replace_mask(A, Some(mask)), Err(Rejection::OutOfRange));
        assert_eq!(session.snapshot(A), before);
    }
}

#[test]
fn whole_mask_updates_preserve_the_last_valid_draft_on_rejection() {
    for tool in [Tool::Gradient, Tool::MaskSlider] {
        let mut session = Session::default();
        session.replace_mask(A, Some(GradientMask::default())).unwrap();
        let id = session.begin(A, 1, tool).unwrap();
        let valid = GradientMask { exposure: -5., ..Default::default() };
        session.update(A, id, Update::Mask(valid)).unwrap();
        let before = session.snapshot(A);
        for mask in invalid_masks() {
            assert_eq!(session.update(A, id, Update::Mask(mask)), Err(Rejection::OutOfRange));
            assert_eq!(session.snapshot(A), before);
        }
        session.commit(A, id).unwrap();
        assert_eq!(session.snapshot(A).committed.mask, Some(valid));
    }
}
