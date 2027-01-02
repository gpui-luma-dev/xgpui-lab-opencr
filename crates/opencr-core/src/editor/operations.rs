//! Session-owned decisions about work. The host dispatches jobs outside the
//! transition and keeps physical worker slots until the jobs actually return.
mod results;
pub use results::{Output, ResultData, MAX_PREVIEW_PIXELS};
use super::view::ViewState;
use super::{ContextId, Document, Edit, NodeId, Rejection, Session, Target, TransactionId};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

// Keep two slots for the desktop's histogram and preview under background load.
const MAX_PENDING: usize = 64;
pub(super) const MAX_BACKGROUND: usize = MAX_PENDING - 2;
const RETAINED: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OperationId(u64);

/// Opaque handle to a destination authorized by the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Destination(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Histogram,
    Preview,
    ComputeEdit,
    Save(Destination),
    Export(Destination),
}

impl Work {
    pub(super) fn interactive(self) -> bool {
        matches!(self, Self::Histogram | Self::Preview)
    }

    pub(super) fn destination(self) -> Option<Destination> {
        match self {
            Self::Save(dest) | Self::Export(dest) => Some(dest),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    /// Only interactive outputs depend on the requesting client's view.
    pub view: Option<ViewState>,
    pub revision: u64,
    pub node: NodeId,
    pub target: Target,
    pub draft: Option<(TransactionId, u64)>,
    pub document: Document,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    operation: OperationId,
    number: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Job {
    pub attempt: Attempt,
    pub work: Work,
    pub input: Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Dispatch,
    Worker,
    InvalidEdit(Rejection),
    InvalidResult,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Completion {
    Derived,
    Proposed(Edit),
    Written,
    Failed(Failure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Succeeded { revision: u64 },
    Failed(Failure),
    Cancelled,
    Superseded,
    Conflict(Rejection),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Queued,
    Running,
    /// The host has permission to perform the irreversible write.
    Writing,
    Finished(Outcome),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Operation {
    pub id: OperationId,
    pub owner: ContextId,
    pub work: Work,
    pub input: Input,
    pub status: Status,
    pub progress: u8,
    pub(crate) exact: bool,
    attempt: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    SessionNotReady,
    QueueFull,
    DestinationBusy,
    NotOwner,
    Unknown,
    TooLate,
}

#[derive(Default)]
pub(super) struct Operations {
    pub(super) sequence: u64,
    active: BTreeMap<OperationId, Operation>,
    finished: VecDeque<Operation>,
    results: VecDeque<results::Stored>,
}

impl Operations {
    pub(super) fn begin_close(&mut self) {
        self.results.clear();
        self.resolve(Outcome::Cancelled, |op| op.work.destination().is_none());
    }

    pub(super) fn saving_other_node(&self, current: NodeId) -> bool {
        self.active.values().any(|op| matches!(op.work, Work::Save(_)) && op.input.node != current)
    }

    pub(super) fn has_file(&self, owner: ContextId) -> bool {
        self.active.values().any(|op| op.owner == owner && op.work.destination().is_some())
    }

    pub(super) fn drained(&self) -> bool {
        self.active.is_empty()
    }

    fn finish(&mut self, id: OperationId, outcome: Outcome) {
        let Some(mut op) = self.active.remove(&id) else { return };
        self.sequence += 1;
        op.status = Status::Finished(outcome);
        if matches!(outcome, Outcome::Succeeded { .. }) {
            op.progress = 100;
        }
        if self.finished.len() == RETAINED {
            let expired = self.finished.pop_front().unwrap();
            self.remove_result(expired.id);
        }
        self.finished.push_back(op);
    }

    fn resolve(&mut self, outcome: Outcome, predicate: impl Fn(&Operation) -> bool) {
        let ids: Vec<_> = self.active.values().filter(|op| predicate(op)).map(|op| op.id).collect();
        for id in ids {
            self.finish(id, outcome);
        }
    }

    fn running(&mut self, attempt: Attempt) -> Option<&mut Operation> {
        self.active
            .get_mut(&attempt.operation)
            .filter(|op| op.attempt == attempt.number && matches!(op.status, Status::Running | Status::Writing))
    }

    pub(super) fn invalidate_view(&mut self, owner: ContextId, old: ViewState, new: ViewState) {
        // Composited chrome and split position do not affect sampled JPEG pixels.
        let original = old.show_original != new.show_original;
        let preview = original
            || old.camera != new.camera
            || old.extent != new.extent
            || old.zone_mask != new.zone_mask
            || old.clipping_warnings != new.clipping_warnings
            || old.gradient_overlay != new.gradient_overlay;
        self.resolve(Outcome::Superseded, |op| {
            op.owner == owner
                && (op.exact || (op.work == Work::Preview && preview) || (op.work == Work::Histogram && original))
        });
    }

    pub(super) fn invalidate_outputs(&mut self, owner: Option<ContextId>, old: Document, new: Document) {
        // Histogram counts precede Levels. The adapter remaps them at display time.
        self.resolve(Outcome::Superseded, |op| {
            owner.is_none_or(|owner| owner == op.owner)
                && (op.exact
                    || op.work == Work::Preview
                    || (op.work == Work::Histogram && (old.mask != new.mask || old.layers != new.layers)))
        });
    }

    pub(super) fn end_draft(&mut self, id: TransactionId) {
        self.remove_draft(id);
        self.resolve(Outcome::Superseded, |op| op.input.draft.is_some_and(|(draft, _)| draft == id));
    }

    pub(super) fn disconnect(&mut self, owner: ContextId) {
        self.remove_owner(owner);
        self.resolve(Outcome::Cancelled, |op| op.owner == owner && op.work.destination().is_none());
    }
}

impl Session {
    pub(super) fn can_request(&self, owner: ContextId, work: Work, exact: bool) -> Result<(), Error> {
        self.lifecycle.ensure_ready().map_err(|_| Error::SessionNotReady)?;
        if let Some(dest) = work.destination()
            && self.operations.active.values().any(|op| op.work.destination() == Some(dest))
        {
            return Err(Error::DestinationBusy);
        }
        if work.interactive() && self.operations.active.values().any(|op| op.owner == owner && op.work == work) {
            return Ok(());
        }
        if self.operations.active.len() >= MAX_PENDING
            || ((exact || !work.interactive())
                && self.operations.active.values().filter(|op| op.exact || !op.work.interactive()).count()
                    >= MAX_BACKGROUND)
        {
            return Err(Error::QueueFull);
        }
        Ok(())
    }

    /// Pins the accepted document without acquiring the writer. A newer interactive
    /// request replaces only this client's demand for the same output.
    pub fn request(&mut self, owner: ContextId, work: Work) -> Result<OperationId, Error> {
        self.enqueue(owner, work, false)
    }

    /// Exact outputs pin all input versions and share background capacity,
    /// leaving reserved slots for the viewport's replaceable samples.
    pub(super) fn enqueue(&mut self, owner: ContextId, work: Work, exact: bool) -> Result<OperationId, Error> {
        self.can_request(owner, work, exact)?;
        if work.interactive() {
            self.operations.resolve(Outcome::Superseded, |op| op.owner == owner && op.work == work);
        }
        self.operations.sequence += 1;
        let state = self.snapshot(owner);
        let draft = state.draft.filter(|d| work.interactive() && d.owner == owner);
        let input = Input {
            view: work.interactive().then(|| self.view(owner)),
            revision: state.revision,
            node: state.node,
            target: state.target,
            draft: draft.map(|d| (d.id, d.updates)),
            document: draft.map_or(state.committed, |d| d.document),
        };
        // Never reuse an ID after a viewport installs a fresh session.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = OperationId(NEXT.fetch_add(1, Ordering::Relaxed));
        self.operations
            .active
            .insert(id, Operation { id, owner, work, input, status: Status::Queued, progress: 0, exact, attempt: 0 });
        Ok(id)
    }

    /// Terminal operations remain queryable for the last 128 completions.
    pub fn operation(&self, id: OperationId) -> Option<Operation> {
        self.operations
            .active
            .get(&id)
            .or_else(|| self.operations.finished.iter().find(|op| op.id == id))
            .copied()
    }

    pub fn dispatch(&mut self, id: OperationId) -> Option<Job> {
        let op = self.operations.active.get_mut(&id)?;
        if op.status != Status::Queued {
            return None;
        }
        self.operations.sequence += 1;
        op.status = Status::Running;
        op.attempt += 1;
        Some(Job { attempt: Attempt { operation: id, number: op.attempt }, work: op.work, input: op.input })
    }

    /// Retry a transient failure before reporting a terminal outcome.
    pub fn retry(&mut self, attempt: Attempt) -> bool {
        let Some(op) = self.operations.running(attempt) else {
            return false;
        };
        if op.status == Status::Writing {
            return false;
        }
        op.status = Status::Queued;
        op.progress = 0;
        self.operations.sequence += 1;
        true
    }

    pub(crate) fn running(&self, attempt: Attempt) -> bool {
        self.operations
            .active
            .get(&attempt.operation)
            .is_some_and(|op| op.attempt == attempt.number && op.status == Status::Running)
    }

    pub fn progress(&mut self, attempt: Attempt, percent: u8) -> bool {
        let Some(op) = self.operations.running(attempt) else {
            return false;
        };
        if percent > 100 || percent < op.progress {
            return false;
        }
        if op.progress == percent {
            return true;
        }
        op.progress = percent;
        self.operations.sequence += 1;
        true
    }

    /// Workers must obtain this acknowledgement before publishing a file.
    pub fn begin_write(&mut self, attempt: Attempt) -> bool {
        let Some(op) = self.operations.running(attempt) else {
            return false;
        };
        if op.work.destination().is_none() || op.status != Status::Running {
            return false;
        }
        op.status = Status::Writing;
        self.operations.sequence += 1;
        true
    }

    pub(super) fn can_cancel_operation(&self, owner: ContextId, id: OperationId) -> Result<(), Error> {
        let op = self.operation(id).ok_or(Error::Unknown)?;
        if op.owner != owner {
            return Err(Error::NotOwner);
        }
        if matches!(op.status, Status::Writing | Status::Finished(_)) {
            return Err(Error::TooLate);
        }
        Ok(())
    }

    pub fn cancel_operation(&mut self, owner: ContextId, id: OperationId) -> Result<(), Error> {
        self.can_cancel_operation(owner, id)?;
        self.operations.finish(id, Outcome::Cancelled);
        self.finish_close();
        Ok(())
    }

    /// A single physical worker can supply an intermediate frame while a newer
    /// sample from the same drag waits. It never satisfies the newer request.
    pub(crate) fn intermediate(&self, attempt: Attempt, latest: Option<OperationId>) -> bool {
        let Some(old) = self.operation(attempt.operation) else {
            return false;
        };
        let Some(next) = latest.and_then(|id| self.operation(id)) else {
            return false;
        };
        old.attempt == attempt.number
            && old.status == Status::Finished(Outcome::Superseded)
            && next.status == Status::Queued
            && old.owner == next.owner
            && old.work == next.work
            && matches!((old.input.draft, next.input.draft),
                (Some((a, earlier)), Some((b, later))) if a == b && earlier < later)
    }

    /// Only a newly accepted success allows an adapter to publish its result.
    /// Obsolete attempts, duplicate completions and foreign sessions return None.
    pub fn complete(&mut self, attempt: Attempt, result: Completion) -> Option<Outcome> {
        let op = *self.operations.running(attempt)?;
        let revision = op.input.revision;
        let outcome = match (op.work, result) {
            (_, Completion::Failed(reason)) => Outcome::Failed(reason),
            (_, Completion::Derived) if op.exact => Outcome::Failed(Failure::InvalidResult),
            (Work::Histogram | Work::Preview, Completion::Derived) => Outcome::Succeeded { revision },
            (Work::ComputeEdit, Completion::Proposed(edit)) => {
                let command = super::Command { revision, target: op.input.target, edit };
                match self.apply(op.owner, command) {
                    Ok(after) => Outcome::Succeeded { revision: after.revision },
                    Err(Rejection::OutOfRange) => Outcome::Failed(Failure::InvalidEdit(Rejection::OutOfRange)),
                    Err(reason) => Outcome::Conflict(reason),
                }
            }
            (Work::Export(_) | Work::Save(_), Completion::Written) if op.status == Status::Writing => {
                if matches!(op.work, Work::Save(_)) {
                    self.mark_saved(op.input.node);
                }
                Outcome::Succeeded { revision }
            }
            _ => return None,
        };
        self.operations.finish(op.id, outcome);
        self.finish_close();
        Some(outcome)
    }
}

#[cfg(test)]
mod tests;
