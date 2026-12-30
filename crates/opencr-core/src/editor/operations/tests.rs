use super::*;
use crate::editor::{Direction, Field, Tool, Update};

const LOCAL: ContextId = ContextId(0);
const REMOTE: ContextId = ContextId(1);

fn start(session: &mut Session, work: Work) -> (OperationId, Job) {
    let id = session.request(REMOTE, work).unwrap();
    (id, session.dispatch(id).unwrap())
}

fn brightness(session: &mut Session, value: i8) {
    let command = session.snapshot(LOCAL).command(Edit::Set(Field::Brightness, value));
    session.apply(LOCAL, command).unwrap();
}

/// A deterministic worker queue. Time advances only when the test asks for it.
#[derive(Default)]
struct Workers {
    tick: u64,
    pending: BTreeMap<u64, (Attempt, Completion)>,
}

impl Workers {
    fn schedule(&mut self, delay: u64, job: Job, result: Completion) {
        assert!(self.pending.insert(self.tick + delay, (job.attempt, result)).is_none());
    }

    fn next(&mut self, session: &mut Session) -> Option<Outcome> {
        let (tick, (attempt, result)) = self.pending.pop_first().unwrap();
        self.tick = tick;
        session.complete(attempt, result)
    }
}

#[test]
fn late_edit_after_undo_conflicts_even_when_content_matches() {
    let mut session = Session::default();
    let mut workers = Workers::default();
    for value in 1..=10 {
        brightness(&mut session, value);
    }
    let (id, job) = start(&mut session, Work::ComputeEdit);
    assert_eq!(job.input.revision, 10);
    workers.schedule(20, job, Completion::Proposed(Edit::ResetBrightness));
    brightness(&mut session, 77);
    let restored = session.traverse(LOCAL, Direction::Undo, 11).unwrap();
    assert_eq!(restored.revision, 12);
    assert_eq!(restored.committed, job.input.document);
    let conflict = Outcome::Conflict(Rejection::StaleRevision);
    assert_eq!(workers.next(&mut session), Some(conflict));
    assert_eq!(session.operation(id).unwrap().status, Status::Finished(conflict));
    assert_eq!(session.snapshot(LOCAL), restored);
    assert_eq!(session.traverse(REMOTE, Direction::Redo, 12).unwrap().basic().brightness, 77);
}

#[test]
fn proposals_recheck_targets_writer_and_arguments_and_commit_once() {
    let mut s = Session::default();
    s.replace_mask(LOCAL, Some(Default::default())).unwrap();
    let edit = Completion::Proposed(Edit::Set(Field::Whites, 42));
    let (_, job) = start(&mut s, Work::ComputeEdit);
    s.select(REMOTE, Target::Gradient).unwrap();
    assert_eq!(s.complete(job.attempt, edit), Some(Outcome::Conflict(Rejection::TargetChanged)));
    let (_, job) = start(&mut s, Work::ComputeEdit);
    let tx = s.begin(LOCAL, 1, Tool::Levels).unwrap();
    assert_eq!(s.complete(job.attempt, edit), Some(Outcome::Conflict(Rejection::EditInProgress)));
    s.cancel(LOCAL, tx).unwrap();
    let (_, job) = start(&mut s, Work::ComputeEdit);
    assert_eq!(
        s.complete(job.attempt, Completion::Proposed(Edit::Set(Field::Whites, 101))),
        Some(Outcome::Failed(Failure::InvalidEdit(Rejection::OutOfRange)))
    );
    let (_, job) = start(&mut s, Work::ComputeEdit);
    assert_eq!(s.complete(job.attempt, edit), Some(Outcome::Succeeded { revision: 2 }));
    assert_eq!(s.complete(job.attempt, edit), None);
    assert_eq!(s.snapshot(REMOTE).basic().whites, 42);
    assert_eq!(s.snapshot(LOCAL).basic().whites, 0);
    assert_eq!(s.snapshot(LOCAL).undo.unwrap().author, REMOTE);
}

#[test]
fn save_and_export_pin_the_committed_input_without_subscribers() {
    let mut s = Session::default();
    brightness(&mut s, 30);
    let tx = s.begin(LOCAL, 1, Tool::Basic(Field::Brightness)).unwrap();
    s.update(LOCAL, tx, Update::Value(80)).unwrap();
    let save = s.request(LOCAL, Work::Save(Destination(1))).unwrap();
    let export = s.request(LOCAL, Work::Export(Destination(2))).unwrap();
    assert_eq!(s.request(REMOTE, Work::Save(Destination(1))), Err(Error::DestinationBusy));
    s.commit(LOCAL, tx).unwrap();
    for id in [export, save] {
        let job = s.dispatch(id).unwrap();
        assert_eq!(job.input.document.levels.basic().brightness, 30);
        assert_eq!(job.input.draft, None);
        assert_eq!(s.complete(job.attempt, Completion::Written), None);
        assert!(s.begin_write(job.attempt));
        assert_eq!(s.cancel_operation(LOCAL, id), Err(Error::TooLate));
        assert!(!s.retry(job.attempt));
        assert_eq!(s.complete(job.attempt, Completion::Written), Some(Outcome::Succeeded { revision: 1 }));
        assert!(s.snapshot(LOCAL).modified);
    }
    assert!(!s.traverse(LOCAL, Direction::Undo, 2).unwrap().modified);
    assert!(s.traverse(LOCAL, Direction::Redo, 3).unwrap().modified);
    let (_, failed) = start(&mut s, Work::Save(Destination(1)));
    assert!(s.begin_write(failed.attempt));
    s.disconnect(REMOTE);
    assert_eq!(
        s.complete(failed.attempt, Completion::Failed(Failure::Worker)),
        Some(Outcome::Failed(Failure::Worker))
    );
    assert!(s.snapshot(LOCAL).modified);
}

#[test]
fn retry_keeps_identity_and_late_failures_cannot_replace_success() {
    let mut s = Session::default();
    let mut workers = Workers::default();
    let (id, first) = start(&mut s, Work::Histogram);
    assert!(s.progress(first.attempt, 60));
    assert!(!s.progress(first.attempt, 59));
    assert!(!s.progress(first.attempt, 101));
    assert_eq!(s.operation(id).unwrap().progress, 60);
    workers.schedule(20, first, Completion::Failed(Failure::Worker));
    assert!(s.retry(first.attempt));
    let second = s.dispatch(id).unwrap();
    assert_ne!(first.attempt, second.attempt);
    assert!(!s.progress(first.attempt, 99));
    workers.schedule(2, second, Completion::Derived);
    assert_eq!(workers.next(&mut s), Some(Outcome::Succeeded { revision: 0 }));
    let result = s.operation(id).unwrap();
    assert_eq!(result.progress, 100);
    assert_eq!(workers.next(&mut s), None);
    assert_eq!(s.operation(id), Some(result));
    assert_eq!(s.snapshot(LOCAL).revision, 0);
}

#[test]
fn cancellation_and_replacement_are_scoped_to_the_consumer_and_session() {
    let mut s = Session::default();
    let queued = s.request(LOCAL, Work::ComputeEdit).unwrap();
    assert_eq!(s.cancel_operation(REMOTE, queued), Err(Error::NotOwner));
    s.cancel_operation(LOCAL, queued).unwrap();
    assert!(s.dispatch(queued).is_none());
    let local = s.request(LOCAL, Work::Preview).unwrap();
    let (id, old) = start(&mut s, Work::Preview);
    let (next, job) = start(&mut s, Work::Preview);
    assert_eq!(s.operation(id).unwrap().status, Status::Finished(Outcome::Superseded));
    assert_eq!(s.complete(old.attempt, Completion::Derived), None);
    assert_eq!(s.operation(local).unwrap().status, Status::Queued);
    s.disconnect(REMOTE);
    assert_eq!(s.operation(next).unwrap().status, Status::Finished(Outcome::Cancelled));
    assert_eq!(s.complete(job.attempt, Completion::Derived), None);
    let (_, old_save) = start(&mut s, Work::Save(Destination(1)));
    s.cancel_operation(REMOTE, old_save.attempt.operation).unwrap();
    assert!(!s.begin_write(old_save.attempt));
    let mut reopened = Session::default();
    let (_, fresh) = start(&mut reopened, Work::Preview);
    assert_eq!(reopened.complete(old.attempt, Completion::Derived), None);
    assert_eq!(reopened.complete(fresh.attempt, Completion::Derived), Some(Outcome::Succeeded { revision: 0 }));
}

#[test]
fn ending_a_draft_retires_its_work_even_without_a_revision_change() {
    let mut s = Session::default();
    let tx = s.begin(REMOTE, 0, Tool::Basic(Field::Brightness)).unwrap();
    s.update(REMOTE, tx, Update::Value(50)).unwrap();
    let (id, job) = start(&mut s, Work::Preview);
    assert_eq!(job.input.draft, Some((tx, 1)));
    assert_eq!(job.input.document.levels.basic().brightness, 50);
    s.cancel(REMOTE, tx).unwrap();
    assert_eq!(s.operation(id).unwrap().status, Status::Finished(Outcome::Superseded));
    assert_eq!(s.complete(job.attempt, Completion::Derived), None);
    assert_eq!(s.snapshot(LOCAL).revision, 0);
}

#[test]
fn only_newer_samples_in_the_same_active_drag_can_use_intermediate_pixels() {
    let mut s = Session::default();
    let tx = s.begin(REMOTE, 0, Tool::Basic(Field::Brightness)).unwrap();
    s.update(REMOTE, tx, Update::Value(50)).unwrap();
    let (_, first) = start(&mut s, Work::Preview);
    s.update(REMOTE, tx, Update::Value(60)).unwrap();
    let next = s.request(REMOTE, Work::Preview).unwrap();
    assert!(s.intermediate(first.attempt, Some(next)));
    assert_eq!(s.complete(first.attempt, Completion::Derived), None);
    assert_eq!(s.operation(next).unwrap().status, Status::Queued);
    s.commit(REMOTE, tx).unwrap();
    assert!(!s.intermediate(first.attempt, Some(next)));
    assert!(s.dispatch(next).is_none());
    let fresh = s.request(REMOTE, Work::Preview).unwrap();
    assert!(!s.intermediate(first.attempt, Some(fresh)));
}

#[test]
fn background_load_is_bounded_and_cannot_block_the_desktop() {
    let mut s = Session::default();
    for _ in 0..MAX_BACKGROUND {
        s.request(REMOTE, Work::ComputeEdit).unwrap();
    }
    assert_eq!(s.request(REMOTE, Work::ComputeEdit), Err(Error::QueueFull));
    let plot = s.request(LOCAL, Work::Histogram).unwrap();
    let preview = s.request(LOCAL, Work::Preview).unwrap();
    for _ in 0..=RETAINED {
        s.request(LOCAL, Work::Preview).unwrap();
    }
    assert!(s.operation(preview).is_none());
    assert!(s.dispatch(plot).is_some());
}

#[test]
fn camera_updates_only_retire_the_owners_preview_and_original_also_replaces_counts() {
    let mut session = Session::default();
    let (preview, first) = start(&mut session, Work::Preview);
    let (histogram, counts) = start(&mut session, Work::Histogram);
    let (_, save) = start(&mut session, Work::Save(Destination(1)));
    let desktop = session.request(LOCAL, Work::Preview).unwrap();
    let mut view = session.view(REMOTE);
    assert_eq!(first.input.view, Some(view));
    assert_eq!(save.input.view, None);
    view.show_status = false;
    session.set_view(REMOTE, view).unwrap();
    assert_eq!(session.operation(preview).unwrap().status, Status::Running);
    let mut view = session.view(REMOTE);
    view.pan([10., 4.]);
    session.set_view(REMOTE, view).unwrap();
    assert_eq!(session.operation(preview).unwrap().status, Status::Finished(Outcome::Superseded));
    assert_eq!(session.complete(first.attempt, Completion::Derived), None);
    assert_eq!(session.operation(histogram).unwrap().status, Status::Running);
    let (_, next) = start(&mut session, Work::Preview);
    assert_eq!(next.input.view, Some(session.view(REMOTE)));
    let mut view = session.view(REMOTE);
    view.show_original = true;
    session.set_view(REMOTE, view).unwrap();
    assert_eq!(session.complete(next.attempt, Completion::Derived), None);
    assert_eq!(session.complete(counts.attempt, Completion::Derived), None);
    assert!(session.dispatch(desktop).is_some());
    assert!(session.begin_write(save.attempt));
    assert_eq!(session.complete(save.attempt, Completion::Written), Some(Outcome::Succeeded { revision: 0 }));
}
