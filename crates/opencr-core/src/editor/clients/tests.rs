mod tools;
mod retention;
mod results;
mod adjustments;
use super::*;
use operations::{Completion, Failure, Outcome, Status};

const A: ClientId = ClientId(12);
const B: ClientId = ClientId(25);
const FILE: Destination = Destination(42);

fn full() -> Grants {
    Grants { edit: true, destinations: vec![FILE] }
}

fn set(value: i8) -> Action {
    Action::Batch { target: Target::Photo, edits: vec![Edit::Set(Field::Brightness, value)] }
}

fn begin() -> Action {
    Action::Begin { target: Target::Photo, field: Field::Contrast }
}

#[test]
fn script_and_remote_share_commands_and_history_without_observers() {
    let workflow = || {
        [
            set(31),
            Action::Batch {
                target: Target::Photo,
                edits: vec![Edit::Set(Field::Whites, 5), Edit::Set(Field::Hard, 28)],
            },
            Action::History(Direction::Undo),
            Action::History(Direction::Redo),
            Action::Export(FILE),
        ]
    };
    let mut results = Vec::new();
    for script in [true, false] {
        let mut host = Host::default();
        let exports = host.register_worker(Worker::Export);
        let key = host.connect(A, full());
        let mut client = host.client(key).unwrap();
        let mut states = vec![];
        let mut output = None;
        for (n, action) in workflow().into_iter().enumerate() {
            let request = client.query().command(CommandId(n as u64 + 1), action.clone());
            assert_eq!(client.can_execute(&request), Ok(()));
            let receipt = if script {
                client.run(action)
            } else {
                client.execute(request)
            }
            .unwrap();
            states.push(client.query().snapshot);
            output = receipt.operation;
        }
        let id = output.unwrap();
        let job = exports.try_recv().unwrap();
        assert_eq!(host.session().operation(id).unwrap().input, job.input);
        assert_eq!(job.input.document, states[1].committed);
        assert!(host.transition(|s| s.begin_write(job.attempt)));
        let outcome = host.transition(|s| s.complete(job.attempt, Completion::Written));
        assert_eq!(outcome, Some(Outcome::Succeeded { revision: 4 }));
        let history = host.client(key).unwrap().history();
        assert_eq!(history.len(), 2);
        results.push((states, outcome, history));
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn access_precedes_replay_and_disconnect_does_not_lose_an_undo_receipt() {
    let mut host = Host::default();
    let first = host.connect(A, full());
    let mut client = host.client(first).unwrap();
    client.run(set(10)).unwrap();
    client.run(set(20)).unwrap();
    let request = client.query().command(CommandId(103), Action::History(Direction::Undo));
    let lost = client.execute(request.clone()).unwrap();
    let observed = client.query();
    assert_eq!(observed.snapshot.basic().brightness, 10);
    host.disconnect(first);
    let restricted = host.connect(A, Grants::default());
    assert!(matches!(host.client(first), Err(Error::Disconnected)));
    let mut reader = host.client(restricted).unwrap();
    assert!(!reader.describe().iter().any(|d| d.name == "history.undo"));
    assert_eq!(reader.execute(request.clone()), Err(Error::Denied));
    let fresh = host.connect(A, full());
    let mut client = host.client(fresh).unwrap();
    assert_eq!(client.execute(request.clone()), Ok(lost));
    assert_eq!(client.query(), observed);
    assert_eq!(client.execute(Envelope { action: set(4), ..request.clone() }), Err(Error::IdReused));
    assert_eq!(
        client.execute(Envelope { id: CommandId(104), ..request.clone() }),
        Err(Error::Rejected(Rejection::StaleRevision))
    );
    for _ in 0..RETRY_WINDOW {
        client.run(set(10)).unwrap();
    }
    assert_eq!(client.execute(request.clone()), Err(Error::RetryExpired));
    assert_eq!(client.query().snapshot, observed.snapshot);
    let mut reopened = Host::default();
    let other = reopened.connect(A, full());
    assert_eq!(reopened.client(other).unwrap().execute(request), Err(Error::WrongSession));
}

#[test]
fn discovery_and_availability_respect_resource_grants_and_batch_validation() {
    let mut host = Host::default();
    let _exports = host.register_worker(Worker::Export);
    let a = host.connect(A, full());
    let b = host.connect(B, Grants { edit: false, destinations: vec![FILE] });
    let mut client = host.client(a).unwrap();
    let view = client.query();
    assert!(client.describe().contains(&set(1).descriptor()));
    let bad = view.command(
        CommandId(1),
        Action::Batch {
            target: Target::Photo,
            edits: vec![Edit::Set(Field::Brightness, 33), Edit::Set(Field::Hard, -101)],
        },
    );
    assert_eq!(client.can_execute(&bad), Err(Error::Batch(1, Rejection::OutOfRange)));
    assert_eq!(client.execute(bad), Err(Error::Batch(1, Rejection::OutOfRange)));
    assert_eq!(client.query(), view);
    let mut wrong = view.command(CommandId(2), set(42));
    wrong.version += 1;
    assert_eq!(client.execute(wrong), Err(Error::UnsupportedVersion));
    let op = client.run(Action::Export(FILE)).unwrap().operation.unwrap();
    let mut reader = host.client(b).unwrap();
    assert!(reader.describe().iter().any(|d| d.name == "document.export" && d.asynchronous));
    assert_eq!(reader.run(Action::Save(FILE)), Err(Error::Denied));
    assert_eq!(reader.run(Action::Export(Destination(7))), Err(Error::Denied));
    assert_eq!(reader.run(Action::Export(FILE)), Err(Error::Operation(operations::Error::DestinationBusy)));
    assert_eq!(reader.operation(op), Err(Error::Denied));
    assert_eq!(reader.observe(Filter::Operation(op)), Err(Error::Denied));
    assert!(matches!(reader.wait(WaitFor::Operation(op), LEASE), Err(Error::Denied)));
    assert_eq!(reader.run(Action::CancelOperation(op)), Err(Error::Denied));
}

#[test]
fn renewable_lease_disconnect_and_late_timers_release_only_the_current_writer() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    let mut owner = host.client(a).unwrap();
    let id = owner.run(begin()).unwrap().transaction.unwrap();
    owner.run(Action::Update(id, 78)).unwrap();
    let mut other = host.client(b).unwrap();
    assert!(other.query().busy);
    assert!(other.query().snapshot.draft.is_none());
    assert_eq!(other.run(Action::Commit(id)), Err(Error::Rejected(Rejection::WrongInteraction)));
    let idle = other.wait(WaitFor::Idle, LEASE * 3).unwrap();
    host.advance_to(LEASE / 2);
    host.client(a).unwrap().run(Action::Renew(id)).unwrap();
    host.advance_to(LEASE);
    assert!(host.client(b).unwrap().query().busy);
    host.advance_to(LEASE + LEASE / 2);
    assert_eq!(idle.try_recv().unwrap().unwrap().revision, 0);
    let mut owner = host.client(a).unwrap();
    let next = owner.run(begin()).unwrap().transaction.unwrap();
    assert_ne!(id, next);
    assert_eq!(owner.run(Action::Update(id, 1)), Err(Error::Rejected(Rejection::WrongInteraction)));
    owner.run(Action::Update(next, 55)).unwrap();
    let pending = owner.wait(WaitFor::Revision(1), LEASE).unwrap();
    host.disconnect(a);
    assert_eq!(pending.try_recv(), Ok(Err(Error::Disconnected)));
    let mut other = host.client(b).unwrap();
    assert!(!other.query().busy);
    assert_eq!(other.query().snapshot.basic().contrast.amount, 0);
    other.run(set(99)).unwrap();
    assert_eq!(other.query().snapshot.revision, 1);
}

#[test]
fn accepted_files_survive_disconnect_and_retries_return_the_pinned_operation() {
    for action in [Action::Export(FILE), Action::Save(FILE)] {
        let mut host = Host::default();
        let writes = host.register_worker(action.descriptor().worker.unwrap());
        let a = host.connect(A, full());
        let b = host.connect(B, full());
        let mut owner = host.client(a).unwrap();
        owner.run(set(12)).unwrap();
        let request = owner.query().command(CommandId(2), action);
        let receipt = owner.execute(request.clone()).unwrap();
        let op = receipt.operation.unwrap();
        host.disconnect(a);
        host.client(b).unwrap().run(set(42)).unwrap();
        let job = writes.try_recv().unwrap();
        assert_eq!(job.input.document.levels.basic().brightness, 12);
        assert!(host.transition(|s| s.begin_write(job.attempt)));
        host.transition(|s| s.complete(job.attempt, Completion::Written));
        let a = host.connect(A, full());
        let mut client = host.client(a).unwrap();
        assert_eq!(client.execute(request), Ok(receipt));
        let result = client.wait(WaitFor::Operation(op), Duration::ZERO).unwrap();
        assert_eq!(result.try_recv().unwrap().unwrap().outcome, Some(Outcome::Succeeded { revision: 1 }));
        assert!(client.query().snapshot.modified);
    }
}

#[test]
fn slow_subscribers_resync_and_waiters_do_not_miss_commits() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    let mut reader = host.client(a).unwrap();
    let start = reader.observe(Filter::Document).unwrap();
    let wait = reader.wait(WaitFor::Revision(1), LEASE).unwrap();
    assert_eq!(reader.poll(start.subscription), Ok(None));
    host.client(b).unwrap().run(set(24)).unwrap();
    let ready = wait.try_recv().unwrap().unwrap();
    let mut reader = host.client(a).unwrap();
    let event = reader.poll(start.subscription).unwrap().unwrap();
    assert_eq!(ready.sequence, event.sequence);
    assert_eq!(event.sequence, start.view.sequence + 1);
    assert!(event.command.is_none());
    assert_eq!(reader.wait(WaitFor::Revision(1), Duration::ZERO).unwrap().try_recv(), Ok(Ok(ready)));
    assert_eq!(reader.wait(WaitFor::Revision(0), LEASE).unwrap().try_recv(), Ok(Err(Error::Superseded)));
    for i in 0..32 {
        host.client(b).unwrap().run(set(i)).unwrap();
    }
    let mut reader = host.client(a).unwrap();
    assert_eq!(reader.poll(start.subscription), Err(Error::ResyncRequired));
    let fresh = reader.observe(Filter::Document).unwrap();
    assert_eq!(fresh.view.snapshot.basic().brightness, 31);
    assert_eq!(reader.poll(fresh.subscription), Ok(None));
}

#[test]
fn operation_events_coalesce_progress_and_timeout_leaves_work_running() {
    let mut host = Host::default();
    let compute = host.register_worker(Worker::ComputeEdit);
    let a = host.connect(A, full());
    let mut client = host.client(a).unwrap();
    let id = client.run(Action::ComputeEdit).unwrap().operation.unwrap();
    let watch = client.observe(Filter::Operation(id)).unwrap();
    assert_eq!(watch.operation.unwrap().status, Status::Running);
    let expired = client.wait(WaitFor::Operation(id), LEASE).unwrap();
    let pending = client.wait(WaitFor::Operation(id), LEASE * 2).unwrap();
    let job = compute.try_recv().unwrap();
    for value in 1..=90 {
        host.transition(|s| s.progress(job.attempt, value));
    }
    host.advance_to(LEASE);
    assert_eq!(expired.try_recv(), Ok(Err(Error::Timeout)));
    let mut client = host.client(a).unwrap();
    assert_eq!(client.poll(watch.subscription).unwrap().unwrap().operation, Some((id, Status::Running, 90)));
    assert_eq!(client.poll(watch.subscription), Ok(None));
    host.transition(|s| s.complete(job.attempt, Completion::Failed(Failure::Worker)));
    let result = pending.try_recv().unwrap().unwrap();
    assert_eq!(result.outcome, Some(Outcome::Failed(Failure::Worker)));
    let mut client = host.client(a).unwrap();
    assert_eq!(client.poll(watch.subscription).unwrap().unwrap().sequence, result.sequence);
    assert_eq!(client.wait(WaitFor::Operation(id), Duration::ZERO).unwrap().try_recv(), Ok(Ok(result)));
}

#[test]
fn delayed_timer_processes_a_lease_before_later_wait_deadlines() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    host.client(a).unwrap().run(begin()).unwrap();
    let mut observer = host.client(b).unwrap();
    let early = observer.wait(WaitFor::Idle, LEASE / 2).unwrap();
    let later = observer.wait(WaitFor::Idle, LEASE * 2).unwrap();
    host.advance_to(LEASE * 3);
    assert_eq!(early.try_recv(), Ok(Err(Error::Timeout)));
    assert_eq!(later.try_recv().unwrap().unwrap().revision, 0);
    assert_eq!(host.next_deadline(), None);
}

#[test]
fn remote_draft_is_private_until_commit_and_keeps_a_separate_target() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    host.transition(|s| s.replace_mask(ContextId(0), Some(Default::default()))).unwrap();
    let mut client = host.client(a).unwrap();
    client.run(Action::Select(Target::Gradient)).unwrap();
    let watch = client.observe(Filter::Document).unwrap();
    let id = client
        .run(Action::Begin { target: Target::Gradient, field: Field::Whites })
        .unwrap()
        .transaction
        .unwrap();
    for n in 1..=40 {
        client.run(Action::Update(id, n)).unwrap();
    }
    assert_eq!(client.poll(watch.subscription).unwrap().unwrap().transaction, Some(id));
    assert_eq!(client.poll(watch.subscription), Ok(None));
    let mut other = host.client(b).unwrap();
    assert_eq!(other.poll(watch.subscription), Err(Error::ResyncRequired));
    assert_eq!(other.query().snapshot.target, Target::Photo);
    assert_eq!(other.query().snapshot.committed.mask.unwrap().basic.whites, 0);
    assert_eq!(other.run(set(5)), Err(Error::Batch(0, Rejection::EditInProgress)));
    host.client(a).unwrap().run(Action::Commit(id)).unwrap();
    let state = host.client(b).unwrap().query();
    assert_eq!(state.snapshot.revision, 2);
    assert_eq!(state.snapshot.committed.mask.unwrap().basic.whites, 40);
    assert_eq!(state.snapshot.basic().whites, 0);
}

#[test]
fn dropping_a_session_resolves_waits_and_a_new_session_cannot_use_old_subscriptions() {
    let mut host = Host::default();
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    let old = client.observe(Filter::Document).unwrap();
    let pending = client.wait(WaitFor::Revision(1), LEASE).unwrap();
    drop(host);
    assert_eq!(pending.try_recv(), Ok(Err(Error::Disconnected)));
    let mut replacement = Host::default();
    let key = replacement.connect(A, full());
    let mut client = replacement.client(key).unwrap();
    let new = client.observe(Filter::Document).unwrap();
    assert_ne!(old.subscription, new.subscription);
    assert_eq!(client.poll(old.subscription), Err(Error::ResyncRequired));
}

#[test]
fn redacting_another_clients_draft_keeps_history_and_edits_blocked() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    host.client(a).unwrap().run(set(10)).unwrap();
    host.client(a).unwrap().run(begin()).unwrap();
    let client = host.client(b).unwrap();
    let v = client.query();
    let cmd = v.command(CommandId(1), Action::History(Direction::Undo));
    assert!(v.busy);
    assert!(v.snapshot.draft.is_none());
    let edit = v.snapshot.command(Edit::Set(Field::Brightness, 20));
    assert_eq!(v.snapshot.available(edit), Err(Rejection::EditInProgress));
    assert_eq!(client.can_execute(&cmd), Err(Error::Rejected(Rejection::EditInProgress)));
    assert_eq!(v.snapshot.history(Direction::Undo, v.snapshot.revision), Err(Rejection::EditInProgress));
}

#[test]
fn cancellation_replays_after_operation_eviction_and_rechecks_destination_access() {
    let mut host = Host::default();
    let compute = host.register_worker(Worker::ComputeEdit);
    let _exports = host.register_worker(Worker::Export);
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    let mut client = host.client(a).unwrap();
    let op = client.run(Action::ComputeEdit).unwrap().operation.unwrap();
    let cancel = client.query().command(CommandId(2), Action::CancelOperation(op));
    let first = client.execute(cancel.clone()).unwrap();
    let export = client.run(Action::Export(FILE)).unwrap().operation.unwrap();
    let stop_export = client.query().command(CommandId(4), Action::CancelOperation(export));
    let stopped = client.execute(stop_export.clone()).unwrap();
    // Fill the shared terminal history without touching A's retry window.
    for _ in 0..128 {
        let mut other = host.client(b).unwrap();
        let op = other.run(Action::ComputeEdit).unwrap().operation.unwrap();
        compute.try_recv().unwrap();
        other.run(Action::CancelOperation(op)).unwrap();
    }
    assert!(host.session().operation(export).is_none());
    let mut client = host.client(a).unwrap();
    assert_eq!(client.can_execute(&cancel), Ok(()));
    assert_eq!(client.execute(cancel), Ok(first));
    let restricted = host.connect(A, Grants { edit: true, destinations: vec![Destination(99)] });
    let mut client = host.client(restricted).unwrap();
    assert_eq!(client.can_execute(&stop_export), Err(Error::Denied));
    assert_eq!(client.execute(stop_export.clone()), Err(Error::Denied));
    let restored = host.connect(A, full());
    assert_eq!(host.client(restored).unwrap().execute(stop_export), Ok(stopped));
}

#[test]
fn unconfigured_host_never_advertises_or_queues_background_commands() {
    let mut host = Host::default();
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    let before = client.query();
    assert!(!client.describe().iter().any(|d| d.asynchronous));
    for (i, (action, kind)) in [
        (Action::ComputeEdit, Worker::ComputeEdit),
        (Action::Save(FILE), Worker::Save),
        (Action::Export(FILE), Worker::Export),
    ]
    .into_iter()
    .enumerate()
    {
        let request = before.command(CommandId(2 * i as u64 + 1), action.clone());
        let error = Error::WorkerUnavailable(kind);
        assert_eq!(client.can_execute(&request), Err(error));
        assert_eq!(client.execute(request.clone()), Err(error));
        assert_eq!(client.execute(request), Err(error));
        assert_eq!(client.run(action), Err(error));
    }
    assert_eq!(client.run(Action::Save(Destination(13))), Err(Error::Denied));
    assert_eq!(client.query(), before);
}

#[test]
fn worker_registration_routes_once_and_replay_survives_shutdown() {
    let mut host = Host::default();
    let jobs = host.register_worker(Worker::ComputeEdit);
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    let commands = client.describe();
    assert!(commands.contains(&Action::ComputeEdit.descriptor()));
    assert!(!commands.contains(&Action::Save(FILE).descriptor()));
    assert_eq!(client.run(Action::Export(FILE)), Err(Error::WorkerUnavailable(Worker::Export)));
    let request = client.query().command(CommandId(2), Action::ComputeEdit);
    let receipt = client.execute(request.clone()).unwrap();
    assert_eq!(client.execute(request.clone()), Ok(receipt));
    let job = jobs.try_recv().unwrap();
    assert_eq!(job.work, Work::ComputeEdit);
    assert!(jobs.is_empty());
    drop(jobs);
    let proposed = Completion::Proposed(Edit::Set(Field::Brightness, 17));
    assert_eq!(host.transition(|s| s.complete(job.attempt, proposed)), Some(Outcome::Succeeded { revision: 1 }));
    let mut client = host.client(key).unwrap();
    assert_eq!(client.query().snapshot.basic().brightness, 17);
    assert!(!client.describe().contains(&Action::ComputeEdit.descriptor()));
    assert_eq!(client.execute(request), Ok(receipt));
    assert_eq!(client.run(Action::ComputeEdit), Err(Error::WorkerUnavailable(Worker::ComputeEdit)));
}

#[test]
fn saturated_worker_queue_rejects_without_creating_an_operation() {
    let mut host = Host::default();
    let jobs = host.register_worker(Worker::ComputeEdit);
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    for _ in 0..operations::MAX_BACKGROUND {
        let id = client.run(Action::ComputeEdit).unwrap().operation.unwrap();
        client.run(Action::CancelOperation(id)).unwrap();
    }
    let before = client.query();
    assert_eq!(client.run(Action::ComputeEdit), Err(Error::Operation(operations::Error::QueueFull)));
    assert_eq!(client.query(), before);
    jobs.try_recv().unwrap();
    assert!(client.run(Action::ComputeEdit).is_ok());
}

#[test]
fn private_view_changes_are_retry_safe_and_survive_document_history_and_reconnect() {
    use crate::editor::view::Comparison;
    let mut host = Host::default();
    let writer = host.connect(A, full());
    let reader = host.connect(B, Grants::default());
    let other = host.client(writer).unwrap().observe(Filter::View).unwrap();
    let mut client = host.client(reader).unwrap();
    let watch = client.observe(Filter::View).unwrap();
    let mut view = watch.view.view_state;
    view.extent = [800, 600];
    view.fit([1600, 1200]);
    view.zoom_at([100., 50.], 2., 0.1);
    view.pan([20., -10.]);
    view.zone_mask.toggle(4);
    view.clipping_warnings = true;
    view.comparison = Some(Comparison::Vertical(0.7));
    assert_eq!(view.camera.center, [880., 660.]);
    assert_eq!(view.camera.zoom, 1.);
    assert!(!view.fitted);
    let request = watch.view.command(CommandId(1), Action::SetView(view));
    assert!(client.describe().contains(&request.action.descriptor()));
    // A concurrent edit advances the document without invalidating the camera request.
    let mut author = host.client(writer).unwrap();
    author.run(set(35)).unwrap();
    let draft = author.run(begin()).unwrap().transaction.unwrap();
    let mut client = host.client(reader).unwrap();
    let document = client.observe(Filter::Document).unwrap();
    assert!(document.view.busy);
    assert_eq!(client.can_execute(&request), Ok(()));
    let receipt = client.execute(request.clone()).unwrap();
    assert_eq!((receipt.revision, receipt.view_revision), (1, 1));
    assert_eq!(client.execute(request.clone()), Ok(receipt));
    assert_eq!(client.run(Action::SetView(view)), Err(Error::Rejected(Rejection::StaleView)));
    view.revision = 1;
    assert_eq!(client.query().view_state, view);
    assert_eq!(client.run(Action::SetView(view)).unwrap().sequence, receipt.sequence);
    assert_eq!(client.poll(document.subscription), Ok(None));
    let event = client.poll(watch.subscription).unwrap().unwrap();
    assert_eq!(event.view_revision, Some(1));
    assert_eq!(event.command, Some(request.id));
    assert_eq!(client.poll(watch.subscription), Ok(None));
    assert_eq!(client.run(set(10)), Err(Error::Denied));
    let mut author = host.client(writer).unwrap();
    assert_eq!(author.poll(other.subscription), Ok(None));
    assert_eq!(author.query().view_state, ViewState::default());
    author.run(Action::Cancel(draft)).unwrap();
    author.run(Action::History(Direction::Undo)).unwrap();
    assert_eq!(author.history().len(), 1);
    assert!(!author.query().snapshot.modified);
    let renewed = host.connect(B, Grants::default());
    let mut client = host.client(renewed).unwrap();
    assert_eq!(client.execute(request), Ok(receipt));
    assert_eq!(client.query().view_state, view);
    assert!(client.query().snapshot.redo.is_some());
}

#[test]
fn malformed_views_are_atomic_and_rapid_camera_updates_coalesce() {
    let mut host = Host::default();
    let key = host.connect(A, Grants::default());
    let mut client = host.client(key).unwrap();
    let watch = client.observe(Filter::View).unwrap();
    for zoom in [0., -1., f32::NAN, f32::INFINITY] {
        let mut view = watch.view.view_state;
        view.camera.zoom = zoom;
        view.show_original = true;
        let request = watch.view.command(CommandId(1), Action::SetView(view));
        assert_eq!(client.can_execute(&request), Err(Error::Rejected(Rejection::OutOfRange)));
        assert_eq!(client.execute(request), Err(Error::Rejected(Rejection::OutOfRange)));
    }
    assert_eq!(client.query(), watch.view);
    for _ in 0..40 {
        let mut view = client.query().view_state;
        view.pan([1., 0.]);
        client.run(Action::SetView(view)).unwrap();
    }
    assert_eq!(client.poll(watch.subscription).unwrap().unwrap().view_revision, Some(40));
    assert_eq!(client.poll(watch.subscription), Ok(None));
    assert_eq!(client.query().snapshot, watch.view.snapshot);
    assert!(client.history().is_empty());
}

#[test]
fn closing_requires_an_explicit_decision_and_retires_drafts_and_waits() {
    let mut host = Host::default();
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    client.run(set(10)).unwrap();
    assert_eq!(host.close(ClosePolicy::IfClean), Err(Rejection::UnsavedChanges));
    let mut client = host.client(key).unwrap();
    let id = client.run(begin()).unwrap().transaction.unwrap();
    client.run(Action::Update(id, 20)).unwrap();
    let before = client.query();
    let watch = client.observe(Filter::Document).unwrap().subscription;
    let wait = client.wait(WaitFor::Revision(2), LEASE).unwrap();
    assert_eq!(host.close(ClosePolicy::IfClean), Err(Rejection::EditInProgress));
    assert_eq!(host.client(key).unwrap().query(), before);
    assert_eq!(host.close(ClosePolicy::Discard), Ok(Lifecycle::Closed));
    assert_eq!(host.next_deadline(), None);
    assert_eq!(wait.try_recv(), Ok(Err(Error::Disconnected)));
    let mut client = host.client(key).unwrap();
    assert_eq!(client.poll(watch).unwrap().unwrap().lifecycle, Lifecycle::Closed);
    assert_eq!(client.query().snapshot.committed, before.snapshot.committed);
    assert!(!client.query().busy);
    assert!(client.describe().is_empty());
    let rejected = Error::Rejected(Rejection::SessionNotReady);
    for action in [set(3), Action::Commit(id), Action::SetView(Default::default()), Action::History(Direction::Undo)] {
        let request = client.query().command(CommandId(10), action);
        assert_eq!(client.can_execute(&request), Err(rejected));
    }
    assert_eq!(client.run(set(3)), Err(rejected));
    assert_eq!(host.close(ClosePolicy::IfClean), Ok(Lifecycle::Closed));
    assert_eq!(host.session().snapshot(ContextId(0)).revision, 1);
}

#[test]
fn close_cancels_replaceable_work_but_drains_accepted_files_and_reports_each_outcome() {
    let mut host = Host::default();
    let compute = host.register_worker(Worker::ComputeEdit);
    let saves = host.register_worker(Worker::Save);
    let exports = host.register_worker(Worker::Export);
    let key = host.connect(A, Grants { edit: true, destinations: vec![FILE, Destination(43)] });
    let mut client = host.client(key).unwrap();
    let mut start = |action| {
        let id = client.run(action).unwrap().operation.unwrap();
        client.wait(WaitFor::Operation(id), LEASE).unwrap()
    };
    let computed = start(Action::ComputeEdit);
    let saved = start(Action::Save(FILE));
    let exported = start(Action::Export(Destination(43)));
    let save = saves.try_recv().unwrap().attempt;
    let export = exports.try_recv().unwrap().attempt;
    let stale = compute.try_recv().unwrap().attempt;
    assert!(host.transition(|s| s.begin_write(save)));
    assert_eq!(host.close(ClosePolicy::IfClean), Ok(Lifecycle::Closing));
    assert_eq!(computed.try_recv().unwrap().unwrap().outcome, Some(Outcome::Cancelled));
    assert_eq!(host.transition(|s| s.complete(stale, Completion::Proposed(Edit::ResetBrightness))), None);
    assert_eq!(host.client(key).unwrap().run(set(2)), Err(Error::Rejected(Rejection::SessionNotReady)));
    assert!(host.transition(|s| s.begin_write(export)));
    host.transition(|s| s.complete(save, Completion::Written));
    assert_eq!(saved.try_recv().unwrap().unwrap().outcome, Some(Outcome::Succeeded { revision: 0 }));
    assert_eq!(host.session().lifecycle(), Lifecycle::Closing);
    host.transition(|s| s.complete(export, Completion::Failed(Failure::Worker)));
    assert_eq!(exported.try_recv().unwrap().unwrap().outcome, Some(Outcome::Failed(Failure::Worker)));
    assert_eq!(host.session().lifecycle(), Lifecycle::Closed);
    assert_eq!(host.transition(|s| s.complete(export, Completion::Written)), None);
}

#[test]
fn clean_close_after_undo_checks_pending_save_nodes() {
    let mut host = Host::default();
    let saves = host.register_worker(Worker::Save);
    let key = host.connect(A, full());
    let mut client = host.client(key).unwrap();
    client.run(set(10)).unwrap();
    client.run(Action::Save(FILE)).unwrap();
    let save = saves.try_recv().unwrap();
    client.run(Action::History(Direction::Undo)).unwrap();
    let before = client.query();
    assert!(!before.snapshot.modified);
    assert_eq!(host.close(ClosePolicy::IfClean), Err(Rejection::UnsavedChanges));
    assert_eq!(host.client(key).unwrap().query(), before);

    assert!(host.transition(|s| s.begin_write(save.attempt)));
    assert_eq!(host.close(ClosePolicy::IfClean), Err(Rejection::UnsavedChanges));
    host.transition(|s| s.complete(save.attempt, Completion::Written));
    assert!(host.client(key).unwrap().query().snapshot.modified);
    assert_eq!(host.close(ClosePolicy::IfClean), Err(Rejection::UnsavedChanges));
    host.client(key).unwrap().run(Action::History(Direction::Redo)).unwrap();
    assert_eq!(host.close(ClosePolicy::IfClean), Ok(Lifecycle::Closed));
}

#[test]
fn clean_close_after_undo_allows_failed_saves_and_unrelated_exports() {
    let mut host = Host::default();
    let saves = host.register_worker(Worker::Save);
    let exports = host.register_worker(Worker::Export);
    let key = host.connect(A, Grants { edit: true, destinations: vec![FILE, Destination(43)] });
    let mut client = host.client(key).unwrap();
    client.run(set(10)).unwrap();
    client.run(Action::Save(FILE)).unwrap();
    client.run(Action::Export(Destination(43))).unwrap();
    client.run(Action::History(Direction::Undo)).unwrap();
    assert_eq!(host.close(ClosePolicy::IfClean), Err(Rejection::UnsavedChanges));
    host.transition(|s| s.complete(saves.try_recv().unwrap().attempt, Completion::Failed(Failure::Worker)));
    assert_eq!(host.close(ClosePolicy::IfClean), Ok(Lifecycle::Closing));
    let export = exports.try_recv().unwrap();
    assert!(host.transition(|s| s.begin_write(export.attempt)));
    host.transition(|s| s.complete(export.attempt, Completion::Written));
    assert_eq!(host.session().lifecycle(), Lifecycle::Closed);
    assert!(!host.client(key).unwrap().query().snapshot.modified);
}
