//! Run the same document workflow in independent sessions without event subscribers.
use super::*;
use opencr_core::editor::{
    ContextId, Edit, Entry, Field, LevelEdit, MaskEdit, Rejection, Snapshot, Target,
    clients::{Action, ClientId, CommandId, Error, Grants, Host, WaitFor, Worker},
    operations::{Completion, Destination, Input, Job, OperationId, Outcome, Status, Work},
};
use opencr_core::engine::{gradient::GradientMask, levels::Handle};
use std::time::Duration;

const FILE: Destination = Destination(42);
const DESKTOP: ContextId = ContextId(0);

#[derive(Debug, Default, PartialEq)]
struct Trace {
    states: Vec<(Snapshot, Vec<Entry>)>,
    operations: Vec<(Work, Input, Outcome)>,
}

impl Trace {
    fn record(&mut self, mut state: Snapshot, mut entries: Vec<Entry>, owner: ContextId) {
        assert!(!state.busy);
        assert!(state.draft.is_none());
        // Context IDs are local to a session. Check attribution before comparing.
        for entry in entries.iter_mut().chain(&mut state.undo).chain(&mut state.redo) {
            assert_eq!(entry.author, owner);
            entry.author = DESKTOP;
        }
        self.states.push((state, entries));
    }

    fn finish(&mut self, host: &mut Host, (id, job): (OperationId, Job), result: Completion) {
        let outcome = host.transition(|s| {
            if result == Completion::Written {
                assert!(s.begin_write(job.attempt));
            }
            s.complete(job.attempt, result).unwrap()
        });
        assert_eq!(host.session().operation(id).unwrap().status, Status::Finished(outcome));
        self.operations.push((job.work, job.input, outcome));
    }
}

fn desktop() -> Trace {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let mut trace = Trace::default();
    let reader = viewport
        .update(&mut cx, |v, cx| v.with_editor(cx, |host| host.connect(ClientId(1), Grants::default())).unwrap());
    let record = |cx: &mut VisualTestContext, trace: &mut Trace| {
        viewport.update(cx, |v, cx| {
            let history = v.with_editor(cx, |host| host.client(reader).unwrap().history()).unwrap();
            trace.record(v.editor_snapshot(), history, DESKTOP);
        });
    };
    let bounds = cx.debug_bounds("basic-brightness").unwrap();
    cx.simulate_click(bounds.center() + gpui::point(bounds.size.width * 0.25, px(0.)), Modifiers::default());
    cx.run_until_parked();
    record(&mut cx, &mut trace);

    // BW Lab has no Save or Compute buttons yet. Submit on the desktop context
    // through the viewport's trusted host, then hold both workers at revision 1.
    let [save, compute] = viewport.update(&mut cx, |v, cx| {
        v.with_editor(cx, |host| {
            [Work::Save(FILE), Work::ComputeEdit].map(|work| {
                let id = host.transition(|s| s.request(DESKTOP, work)).unwrap();
                (id, host.transition(|s| s.dispatch(id)).unwrap())
            })
        })
        .unwrap()
    });
    let finish = |cx: &mut VisualTestContext, trace: &mut Trace, pending, result| {
        viewport.update(cx, |v, cx| {
            v.with_editor(cx, |host| trace.finish(host, pending, result)).unwrap();
        });
        cx.run_until_parked();
    };
    click(&mut cx, "basic-reset");
    finish(&mut cx, &mut trace, save, Completion::Written);
    record(&mut cx, &mut trace);
    click(&mut cx, "undo");
    finish(&mut cx, &mut trace, compute, Completion::Proposed(Edit::Set(Field::Whites, 20)));
    record(&mut cx, &mut trace);
    click(&mut cx, "redo");
    record(&mut cx, &mut trace);
    for button in ["mask-add", "mask-invert"] {
        click(&mut cx, button);
        record(&mut cx, &mut trace);
    }
    click(&mut cx, "levels-black");
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    record(&mut cx, &mut trace);
    for button in ["levels-reset", "mask-remove"] {
        click(&mut cx, button);
        record(&mut cx, &mut trace);
    }
    trace
}

#[derive(Clone, Copy, Debug)]
enum Driver {
    Script,
    Remote,
}

fn headless(driver: Driver) -> Trace {
    let mut host = Host::default();
    let saves = host.register_worker(Worker::Save);
    let computations = host.register_worker(Worker::ComputeEdit);
    let key = host.connect(ClientId(7), Grants { edit: true, destinations: vec![FILE] });
    let mut trace = Trace::default();
    let mut next = 0;
    let mut submit = |host: &mut Host, action| {
        let mut client = host.client(key).unwrap();
        match driver {
            Driver::Script => client.run(action).unwrap(),
            Driver::Remote => {
                next += 1;
                let request = client.query().command(CommandId(next), action);
                client.can_execute(&request).unwrap();
                client.execute(request).unwrap()
            }
        }
    };
    let edit = |edit| Action::Batch { target: Target::Photo, edits: vec![edit] };
    submit(&mut host, edit(Edit::Set(Field::Brightness, 50)));
    let [save, compute] = [(Action::Save(FILE), saves), (Action::ComputeEdit, computations)].map(|(action, jobs)| {
        let id = submit(&mut host, action).operation.unwrap();
        (id, jobs.try_recv().unwrap())
    });
    let owner = host.client(key).unwrap().operation(save.0).unwrap().owner;
    assert_ne!(owner, DESKTOP);
    let record = |host: &mut Host, trace: &mut Trace| {
        let client = host.client(key).unwrap();
        trace.record(client.query().snapshot, client.history(), owner);
    };
    record(&mut host, &mut trace);
    submit(&mut host, edit(Edit::ResetBrightness));
    trace.finish(&mut host, save, Completion::Written);
    record(&mut host, &mut trace);
    submit(&mut host, Action::History(Direction::Undo));
    trace.finish(&mut host, compute, Completion::Proposed(Edit::Set(Field::Whites, 20)));
    record(&mut host, &mut trace);
    submit(&mut host, Action::History(Direction::Redo));
    record(&mut host, &mut trace);

    submit(&mut host, Action::Mask(MaskEdit::Create(GradientMask::default().shape)));
    submit(&mut host, Action::Select(Target::Gradient));
    submit(&mut host, Action::Activate(Some(Tool::Gradient)));
    record(&mut host, &mut trace);
    let id = submit(&mut host, Action::BeginMask).transaction.unwrap();
    submit(&mut host, Action::UpdateMask(id, MaskEdit::Inverted(true)));
    submit(&mut host, Action::Commit(id));
    record(&mut host, &mut trace);
    let id = submit(&mut host, Action::BeginLevels).transaction.unwrap();
    submit(&mut host, Action::UpdateLevels(id, LevelEdit::Move(Handle::Black, 1. / 255.)));
    submit(&mut host, Action::Commit(id));
    record(&mut host, &mut trace);
    for action in [Action::Levels(LevelEdit::Reset), Action::Mask(MaskEdit::Remove)] {
        submit(&mut host, action);
        record(&mut host, &mut trace);
    }

    // Query only after both workers finish. Neither subscriptions nor pending waits drive work.
    let mut client = host.client(key).unwrap();
    for ((id, _), (_, _, outcome)) in [save, compute].into_iter().zip(&trace.operations) {
        let done = client.wait(WaitFor::Operation(id), Duration::ZERO).unwrap();
        assert_eq!(done.try_recv().unwrap().unwrap().outcome, Some(*outcome));
    }
    trace
}

#[test]
fn desktop_script_and_remote_agree_on_edits_history_and_operation_outcomes() {
    let expected = desktop();
    let states = &expected.states;
    assert_eq!(states.len(), 9);
    assert_eq!(states[4].0.target, Target::Gradient);
    assert_eq!(states[4].0.active_tool, Some(Tool::Gradient));
    assert!(states[5].0.committed.mask.unwrap().inverted);
    assert_eq!(states[6].0.committed.levels.point(Handle::Black)[0], 1. / 255.);
    assert_eq!(states[7].0.committed, states[5].0.committed);
    assert_eq!(states[8].0.committed, states[3].0.committed);
    assert_eq!(states[8].0.target, Target::Photo);
    for (index, (brightness, modified, entries)) in
        [(50, true, 1), (0, true, 2), (50, false, 2), (0, true, 2)].into_iter().enumerate()
    {
        let (state, history) = &states[index];
        assert_eq!(state.revision, index as u64 + 1);
        assert_eq!(state.basic().brightness, brightness);
        assert_eq!(state.modified, modified);
        assert_eq!(history.len(), entries);
    }
    assert_eq!(states[2].0.committed, states[0].0.committed);
    assert_eq!(states[2].0.node, states[0].0.node);
    assert_eq!(states[2].0.redo, states[1].0.undo);
    assert_eq!(states[3].0, Snapshot { revision: 4, ..states[1].0 });
    assert_eq!(states[3].1, states[1].1);
    let pinned = Input {
        view: None,
        revision: 1,
        node: states[0].0.node,
        target: Target::Photo,
        draft: None,
        document: states[0].0.committed,
    };
    assert_eq!(
        expected.operations,
        [
            (Work::Save(FILE), pinned, Outcome::Succeeded { revision: 1 }),
            (Work::ComputeEdit, pinned, Outcome::Conflict(Rejection::StaleRevision)),
        ]
    );
    for driver in [Driver::Script, Driver::Remote] {
        assert_eq!(headless(driver), expected, "{driver:?}");
    }
}

#[test]
fn viewport_clients_cannot_queue_unimplemented_background_commands() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    viewport.update(&mut cx, |v, cx| {
        v.with_editor(cx, |host| {
            let key = host.connect(ClientId(9), Grants { edit: true, destinations: vec![FILE] });
            let mut client = host.client(key).unwrap();
            assert!(!client.describe().iter().any(|d| d.asynchronous));
            assert_eq!(client.run(Action::Save(FILE)), Err(Error::WorkerUnavailable(Worker::Save)));
            assert_eq!(client.run(Action::Export(FILE)), Err(Error::WorkerUnavailable(Worker::Export)));
            assert_eq!(client.run(Action::ComputeEdit), Err(Error::WorkerUnavailable(Worker::ComputeEdit)));
        })
        .unwrap();
    });
}

#[test]
fn desktop_zoom_and_comparison_leave_a_remote_camera_and_overlays_alone() {
    use opencr_core::editor::view::Comparison;
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    let (key, remote, desktop, document) = viewport.update(&mut cx, |v, cx| {
        let desktop = v.view_state();
        let document = v.editor_snapshot();
        let (key, remote) = v
            .with_editor(cx, |host| {
                let key = host.connect(ClientId(7), Grants::default());
                let mut client = host.client(key).unwrap();
                let mut view = client.query().view_state;
                view.extent = [320, 240];
                view.fit([1200, 800]);
                view.pan([15., -5.]);
                view.zone_mask.toggle(3);
                view.show_original = true;
                view.comparison = Some(Comparison::Horizontal(0.25));
                client.run(Action::SetView(view)).unwrap();
                (key, client.query().view_state)
            })
            .unwrap();
        assert_eq!(v.view_state(), desktop);
        (key, remote, desktop, document)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("compare-divider").is_none());
    click(&mut cx, "tool-compare");
    let position = cx.debug_bounds("photo").unwrap().center() + gpui::point(px(50.), px(0.));
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(200.))),
        ..Default::default()
    });
    cx.run_until_parked();
    viewport.update(&mut cx, |v, cx| {
        let updated = v.view_state();
        assert!(updated.camera.zoom > desktop.camera.zoom);
        assert!(!updated.fitted);
        assert_eq!(updated.comparison, Some(Comparison::Vertical(0.5)));
        assert_eq!(v.editor_snapshot(), document);
        v.with_editor(cx, |host| {
            assert_eq!(host.session().view(opencr_core::editor::ContextId(0)), updated);
            assert_eq!(host.client(key).unwrap().query().view_state, remote);
        })
        .unwrap();
    });
}

#[test]
fn remote_mask_and_levels_project_to_the_desktop_only_on_commit() {
    let (app, window) = start();
    let mut cx = gradient_workspace(&app, window);
    click(&mut cx, "mask-add");
    let viewport = window.update(&mut cx, |this, _, _| this.viewport.clone()).unwrap();
    viewport.update(&mut cx, |v, cx| {
        let (key, id) = v
            .with_editor(cx, |host| {
                let key = host.connect(ClientId(12), Grants { edit: true, ..Default::default() });
                let mut client = host.client(key).unwrap();
                let id = client.run(Action::BeginMask).unwrap().transaction.unwrap();
                client.run(Action::UpdateMask(id, MaskEdit::Exposure(1.5))).unwrap();
                (key, id)
            })
            .unwrap();
        assert_eq!(v.adjustments().gradient_mask.unwrap().exposure, 0.);
        v.with_editor(cx, |host| {
            let mut client = host.client(key).unwrap();
            let commit = client.query().command(CommandId(3), Action::Commit(id));
            let receipt = client.execute(commit.clone()).unwrap();
            assert_eq!(client.execute(commit), Ok(receipt));
            client.run(Action::Levels(LevelEdit::Move(Handle::Middle, 0.7))).unwrap();
        })
        .unwrap();
        assert_eq!(v.adjustments().gradient_mask.unwrap().exposure, 1.5);
        assert_eq!(v.levels().point(Handle::Middle)[0], 0.7);
        assert!(v.editing_gradient());
        v.with_editor(cx, |host| host.client(key).unwrap().run(Action::Mask(MaskEdit::Remove)).unwrap())
            .unwrap();
        assert!(!v.editing_gradient());
        assert!(v.adjustments().gradient_mask.is_none());
        assert!(!v.gradient_overlay_visible());
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("mask-add").is_some());
}
