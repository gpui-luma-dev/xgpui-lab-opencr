use super::*;
use crate::{
    editor::{LevelEdit, MaskEdit},
    engine::{
        gradient::{Ellipse, GradientMask, Shape},
        levels::Handle,
    },
};

fn linear() -> MaskEdit {
    MaskEdit::Create(GradientMask::default().shape)
}

#[test]
fn mixed_batch_is_one_history_entry_and_removal_reconciles_every_client() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    let mut client = host.client(a).unwrap();
    let before = client.query();
    let action = Action::Batch {
        target: Target::Photo,
        edits: vec![
            Edit::Set(Field::Brightness, 25),
            Edit::Levels(LevelEdit::Move(Handle::Middle, 0.6)),
            Edit::Mask(linear()),
            Edit::Mask(MaskEdit::Exposure(-1.5)),
        ],
    };
    let request = before.command(CommandId(1), action);
    client.can_execute(&request).unwrap();
    let receipt = client.execute(request.clone()).unwrap();
    assert_eq!(client.execute(request), Ok(receipt));
    let state = client.query().snapshot;
    assert_eq!(state.revision, 1);
    assert_eq!(state.target, Target::Photo);
    assert_eq!(state.basic().brightness, 25);
    assert_eq!(state.committed.levels.point(Handle::Middle)[0], 0.6);
    assert_eq!(state.committed.mask.unwrap().exposure, -1.5);
    assert_eq!(client.history().len(), 1);
    let entry = state.undo.unwrap();
    assert!(entry.levels_changed && entry.mask_changed);
    client.run(Action::History(Direction::Undo)).unwrap();
    assert_eq!(client.query().snapshot.committed, before.snapshot.committed);
    client.run(Action::History(Direction::Redo)).unwrap();
    client.run(Action::Select(Target::Gradient)).unwrap();
    client
        .run(Action::Batch { target: Target::Gradient, edits: vec![Edit::Set(Field::Whites, 18)] })
        .unwrap();
    client.run(Action::Levels(LevelEdit::Reset)).unwrap();
    let reset = client.query().snapshot;
    assert_eq!(reset.committed.levels.point(Handle::Middle)[0], 0.5);
    assert_eq!(reset.committed.levels.basic().brightness, 25);
    assert_eq!(reset.basic().whites, 18);
    assert_eq!(reset.target, Target::Gradient);
    client.run(Action::Mask(MaskEdit::Inverted(true))).unwrap();
    assert_eq!(client.query().snapshot.basic().whites, 18);
    host.client(b).unwrap().run(Action::Select(Target::Gradient)).unwrap();
    host.client(a).unwrap().run(Action::Mask(MaskEdit::Remove)).unwrap();
    for key in [a, b] {
        let state = host.client(key).unwrap().query().snapshot;
        assert_eq!(state.target, Target::Photo);
        assert!(state.committed.mask.is_none());
    }
}

#[test]
fn invalid_batches_leave_the_selected_mask_and_curve_intact() {
    let mut host = Host::default();
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    client.run(Action::Mask(linear())).unwrap();
    client.run(Action::Select(Target::Gradient)).unwrap();
    let before = client.query();
    for (edits, index, reason) in [
        (
            vec![Edit::Mask(MaskEdit::Rotation(45.)), Edit::Levels(LevelEdit::Move(Handle::Middle, 1.5))],
            0,
            Rejection::NotRadial,
        ),
        (vec![Edit::Mask(MaskEdit::Remove), Edit::Set(Field::Blacks, 5)], 1, Rejection::MissingGradient),
        (
            vec![Edit::Levels(LevelEdit::Move(Handle::Black, 0.2)), Edit::Mask(MaskEdit::Feather(0.5))],
            1,
            Rejection::NotRadial,
        ),
        (
            vec![Edit::Mask(MaskEdit::Exposure(2.)), Edit::Levels(LevelEdit::Move(Handle::White, f32::NAN))],
            1,
            Rejection::OutOfRange,
        ),
    ] {
        let action = Action::Batch { target: Target::Gradient, edits };
        assert_eq!(client.run(action), Err(Error::Batch(index, reason)));
        assert_eq!(client.query(), before);
        assert_eq!(client.history().len(), 1);
    }
}

#[test]
fn typed_drafts_reject_wrong_tools_and_keep_partial_updates_private() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    let mut client = host.client(a).unwrap();
    assert_eq!(client.run(Action::BeginMask), Err(Error::Rejected(Rejection::MissingGradient)));
    client.run(Action::Mask(linear())).unwrap();
    let initial = client.query().snapshot;
    let id = client.run(Action::BeginMask).unwrap().transaction.unwrap();
    let wrong = Action::UpdateLevels(id, LevelEdit::Reset);
    let request = client.query().command(CommandId(4), wrong);
    assert_eq!(client.can_execute(&request), Err(Error::Rejected(Rejection::WrongInteraction)));
    assert_eq!(client.execute(request), Err(Error::Rejected(Rejection::WrongInteraction)));
    assert_eq!(client.run(Action::Update(id, 10)), Err(Error::Rejected(Rejection::WrongInteraction)));
    assert_eq!(
        client.run(Action::UpdateMask(id, MaskEdit::Remove)),
        Err(Error::Rejected(Rejection::WrongInteraction))
    );
    for edit in [
        MaskEdit::Shape(Shape::Radial(Ellipse::default())),
        MaskEdit::Rotation(-45.),
        MaskEdit::Feather(0.75),
        MaskEdit::Exposure(1.),
        MaskEdit::Inverted(true),
    ] {
        client.run(Action::UpdateMask(id, edit)).unwrap();
    }
    let draft = client.query().snapshot.draft.unwrap();
    assert_eq!(draft.target, Target::Gradient);
    assert_eq!(draft.updates, 5);
    let mask = draft.document.mask.unwrap();
    assert_eq!(mask.shape, Shape::Radial(Ellipse { angle: -45., feather: 0.75, ..Default::default() }));
    assert!(mask.inverted);
    assert_eq!(mask.exposure, 1.);
    let mut other = host.client(b).unwrap();
    assert_eq!(other.query().snapshot.committed, initial.committed);
    assert!(other.query().snapshot.draft.is_none());
    assert_eq!(
        other.run(Action::UpdateMask(id, MaskEdit::Exposure(2.))),
        Err(Error::Rejected(Rejection::WrongInteraction))
    );
    assert_eq!(other.run(Action::Levels(LevelEdit::Reset)), Err(Error::Rejected(Rejection::EditInProgress)));
    let mut client = host.client(a).unwrap();
    client.run(Action::Commit(id)).unwrap();
    let committed = client.query().snapshot;
    assert_eq!(committed.revision, 2);
    assert_eq!(committed.committed, draft.document);
    let id = client.run(Action::BeginLevels).unwrap().transaction.unwrap();
    client.run(Action::UpdateLevels(id, LevelEdit::Move(Handle::Black, 0.2))).unwrap();
    client.run(Action::Cancel(id)).unwrap();
    assert_eq!(client.query().snapshot, committed);
    let id = client.run(Action::BeginLevels).unwrap().transaction.unwrap();
    client.run(Action::UpdateLevels(id, LevelEdit::Move(Handle::White, 0.8))).unwrap();
    host.advance_to(LEASE);
    assert_eq!(host.client(a).unwrap().query().snapshot, committed);
}

#[test]
fn discovery_permissions_staleness_and_numeric_guards_agree_with_execution() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, Grants::default());
    let mut editor = host.client(a).unwrap();
    let stale = editor.query().command(CommandId(2), Action::Levels(LevelEdit::Reset));
    let id = editor.run(Action::BeginLevels).unwrap().transaction.unwrap();
    let actions = [
        Action::Levels(LevelEdit::Reset),
        Action::Mask(linear()),
        Action::BeginMask,
        Action::BeginLevels,
        Action::UpdateLevels(id, LevelEdit::Reset),
        Action::UpdateMask(id, MaskEdit::Exposure(0.)),
    ];
    for action in &actions {
        assert!(editor.describe().contains(&action.descriptor()));
    }
    let mut reader = host.client(b).unwrap();
    for action in actions {
        assert!(!reader.describe().contains(&action.descriptor()));
        assert_eq!(reader.run(action), Err(Error::Denied));
    }
    let mut client = host.client(a).unwrap();
    client.run(Action::Cancel(id)).unwrap();
    client.run(Action::Mask(linear())).unwrap();
    assert_eq!(
        client.execute(Envelope { id: CommandId(4), ..stale }),
        Err(Error::Rejected(Rejection::StaleRevision))
    );
    let before = client.query();
    for action in [
        Action::Levels(LevelEdit::Move(Handle::Black, -0.1)),
        Action::Mask(MaskEdit::Exposure(f32::INFINITY)),
        Action::Mask(MaskEdit::Shape(Shape::Linear { full: [0.; 2], clear: [0.; 2] })),
        Action::Mask(MaskEdit::Shape(Shape::Radial(Ellipse { radii: [0., 0.1], ..Default::default() }))),
        Action::Mask(MaskEdit::Rotation(181.)),
        Action::Mask(MaskEdit::Feather(f32::NAN)),
    ] {
        let request = before.command(CommandId(5), action);
        assert_eq!(client.can_execute(&request), Err(Error::Rejected(Rejection::OutOfRange)));
        assert_eq!(client.execute(request), Err(Error::Rejected(Rejection::OutOfRange)));
    }
    assert_eq!(client.query(), before);
}

#[test]
fn removing_the_selected_mask_does_not_block_a_global_curve_edit_in_the_same_batch() {
    let mut host = Host::default();
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    client.run(Action::Mask(linear())).unwrap();
    client.run(Action::Select(Target::Gradient)).unwrap();
    let action = Action::Batch {
        target: Target::Gradient,
        edits: vec![Edit::Mask(MaskEdit::Remove), Edit::Levels(LevelEdit::Move(Handle::Middle, 0.4))],
    };
    client.run(action).unwrap();
    let state = client.query().snapshot;
    assert_eq!(state.target, Target::Photo);
    assert_eq!(state.committed.levels.point(Handle::Middle)[0], 0.4);
    assert_eq!(state.revision, 2);
}
